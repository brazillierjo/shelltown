//! Process launcher of the engine: `posix_spawn`, arguments as an array, never a shell, allow-listed environment,
//! no descriptor inherited beyond stdio (F5, F25). Here, only for short commands whose output is read.
use std::ffi::CString;
use std::io::{self, Read};
use std::os::fd::{AsRawFd, FromRawFd, RawFd};
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::time::{Duration, Instant};

/// Result of a command.
#[derive(Debug)]
pub struct Captured {
    pub stdout: Vec<u8>,
    /// Empty unless the call asked for it (`run_capture_in`).
    pub stderr: Vec<u8>,
    pub status: Option<i32>,
    pub timed_out: bool,
}

fn cstring(text: &str) -> io::Result<CString> {
    CString::new(text).map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "octet nul"))
}

fn check(rc: libc::c_int) -> io::Result<()> {
    if rc != 0 {
        return Err(io::Error::from_raw_os_error(rc));
    }
    Ok(())
}

/// The child starts in `dir`. The `_np` form exists since macOS 10.15; `posix_spawn_file_actions_addchdir`, its POSIX name,
/// only since macOS 26: on an older macOS, calling it jumped to address 0 and the engine crashed at its first spawn, at every
/// launch (`scripts/check-min-macos.sh` now checks every import at build time).
///
/// # Safety
/// `actions` must have been initialised by `posix_spawn_file_actions_init`.
unsafe fn add_chdir(
    actions: &mut libc::posix_spawn_file_actions_t,
    dir: &CString,
) -> io::Result<()> {
    check(unsafe { libc::posix_spawn_file_actions_addchdir_np(actions, dir.as_ptr()) })
}

fn set_nonblocking(fd: RawFd) {
    unsafe {
        let flags = libc::fcntl(fd, libc::F_GETFL);
        libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK);
    }
}

/// Runs `path` with `args` and `env`, in `/`, stdin and stderr on `/dev/null`. Reads at most `max_stdout` bytes, and kills
/// the process after `timeout`. Blocking: call it outside the engine loop.
pub fn run_capture(
    path: &Path,
    args: &[&str],
    env: &[(&str, &str)],
    timeout: Duration,
    max_stdout: usize,
) -> io::Result<Captured> {
    run_capture_inner(
        path,
        args,
        env,
        timeout,
        max_stdout,
        None,
        &Place::default(),
    )
}

/// Where and how a command runs when it is not one of the short calls above.
#[derive(Default)]
pub struct Place<'a> {
    /// Working folder; `/` when absent.
    pub cwd: Option<&'a Path>,
    /// Keep at most this many bytes of the error output (it is on `/dev/null` otherwise).
    pub stderr_max: Option<usize>,
    /// The command runs in a process group of its own: its output is read until it closes or the command itself ends (even if
    /// something it started keeps the pipe open), then whatever is left of that group is killed, at the deadline too.
    pub own_group: bool,
}

/// Has this child ended? Looked at with `WNOWAIT`: it stays a zombie for its reaper, and its group's number stays its own.
fn ended(pid: libc::pid_t) -> bool {
    // SAFETY: a zeroed siginfo_t is a valid value to be filled.
    let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
    let rc = unsafe {
        libc::waitid(
            libc::P_PID,
            pid as libc::id_t,
            &mut info,
            libc::WEXITED | libc::WNOHANG | libc::WNOWAIT,
        )
    };
    rc == 0 && info.si_pid != 0
}

/// Like `run_capture`, in `place.cwd`, optionally keeping the beginning of the error output. Blocking: outside the engine loop.
pub fn run_capture_in(
    path: &Path,
    args: &[&str],
    env: &[(&str, &str)],
    timeout: Duration,
    max_stdout: usize,
    place: &Place,
) -> io::Result<Captured> {
    run_capture_inner(path, args, env, timeout, max_stdout, None, place)
}

/// Like `run_capture`, but standard input is `input` (4 KiB at most): so as not to put a secret in the arguments,
/// which any process of the same user can read during the call.
pub fn run_capture_stdin(
    path: &Path,
    args: &[&str],
    env: &[(&str, &str)],
    timeout: Duration,
    max_stdout: usize,
    input: &[u8],
) -> io::Result<Captured> {
    if input.len() > 4096 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "input too long",
        ));
    }
    run_capture_inner(
        path,
        args,
        env,
        timeout,
        max_stdout,
        Some(input),
        &Place::default(),
    )
}

fn run_capture_inner(
    path: &Path,
    args: &[&str],
    env: &[(&str, &str)],
    timeout: Duration,
    max_stdout: usize,
    input: Option<&[u8]>,
    place: &Place,
) -> io::Result<Captured> {
    let program = CString::new(path.as_os_str().as_bytes())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "octet nul"))?;
    let mut argv_owned = vec![program.clone()];
    for a in args {
        argv_owned.push(cstring(a)?);
    }
    let mut argv: Vec<*mut libc::c_char> = argv_owned
        .iter()
        .map(|s| s.as_ptr() as *mut libc::c_char)
        .collect();
    argv.push(std::ptr::null_mut());
    let env_owned: Vec<CString> = env
        .iter()
        .map(|(k, v)| cstring(&format!("{k}={v}")))
        .collect::<io::Result<_>>()?;
    let mut envp: Vec<*mut libc::c_char> = env_owned
        .iter()
        .map(|s| s.as_ptr() as *mut libc::c_char)
        .collect();
    envp.push(std::ptr::null_mut());

    let mut pipe_fds = [0; 2];
    if unsafe { libc::pipe(pipe_fds.as_mut_ptr()) } != 0 {
        return Err(io::Error::last_os_error());
    }
    let (read_end, write_end) = (pipe_fds[0], pipe_fds[1]);
    unsafe {
        libc::fcntl(read_end, libc::F_SETFD, libc::FD_CLOEXEC);
        libc::fcntl(write_end, libc::F_SETFD, libc::FD_CLOEXEC);
    }
    set_nonblocking(read_end);
    let mut reader = unsafe { std::fs::File::from_raw_fd(read_end) };
    let writer_guard = unsafe { std::fs::File::from_raw_fd(write_end) };

    // Error output: a second pipe when the caller wants it, `/dev/null` otherwise.
    let mut err_pipe = [-1; 2];
    if place.stderr_max.is_some() {
        if unsafe { libc::pipe(err_pipe.as_mut_ptr()) } != 0 {
            return Err(io::Error::last_os_error());
        }
        unsafe {
            libc::fcntl(err_pipe[0], libc::F_SETFD, libc::FD_CLOEXEC);
            libc::fcntl(err_pipe[1], libc::F_SETFD, libc::FD_CLOEXEC);
        }
        set_nonblocking(err_pipe[0]);
    }
    let mut err_reader =
        (err_pipe[0] >= 0).then(|| unsafe { std::fs::File::from_raw_fd(err_pipe[0]) });
    let err_writer = (err_pipe[1] >= 0).then(|| unsafe { std::fs::File::from_raw_fd(err_pipe[1]) });

    // Standard input: a pipe already filled and closed on the write side, or /dev/null.
    let stdin_pipe: Option<std::fs::File> = match input {
        None => None,
        Some(bytes) => {
            use std::io::Write;
            let mut fds = [0; 2];
            if unsafe { libc::pipe(fds.as_mut_ptr()) } != 0 {
                return Err(io::Error::last_os_error());
            }
            unsafe {
                libc::fcntl(fds[0], libc::F_SETFD, libc::FD_CLOEXEC);
                libc::fcntl(fds[1], libc::F_SETFD, libc::FD_CLOEXEC);
            }
            let mut w = unsafe { std::fs::File::from_raw_fd(fds[1]) };
            let r = unsafe { std::fs::File::from_raw_fd(fds[0]) };
            w.write_all(bytes)?;
            drop(w);
            Some(r)
        }
    };
    let mut actions: libc::posix_spawn_file_actions_t = std::ptr::null_mut();
    let mut attrs: libc::posix_spawnattr_t = std::ptr::null_mut();
    let spawned = unsafe {
        check(libc::posix_spawn_file_actions_init(&mut actions))?;
        check(libc::posix_spawnattr_init(&mut attrs))?;
        let result = (|| -> io::Result<libc::pid_t> {
            // Only these three descriptors survive the exec. The engine ignores SIGTERM (kqueue tells it): the child,
            // on the other hand, starts again with default signals and no mask.
            let mut flags = libc::POSIX_SPAWN_CLOEXEC_DEFAULT
                | libc::POSIX_SPAWN_SETSIGDEF
                | libc::POSIX_SPAWN_SETSIGMASK;
            if place.own_group {
                flags |= libc::POSIX_SPAWN_SETPGROUP;
                check(libc::posix_spawnattr_setpgroup(&mut attrs, 0))?;
            }
            check(libc::posix_spawnattr_setflags(
                &mut attrs,
                flags as libc::c_short,
            ))?;
            let mut every: libc::sigset_t = std::mem::zeroed();
            libc::sigfillset(&mut every);
            check(libc::posix_spawnattr_setsigdefault(&mut attrs, &every))?;
            let mut none: libc::sigset_t = std::mem::zeroed();
            libc::sigemptyset(&mut none);
            check(libc::posix_spawnattr_setsigmask(&mut attrs, &none))?;
            let dev_null = cstring("/dev/null")?;
            match &stdin_pipe {
                Some(r) => check(libc::posix_spawn_file_actions_adddup2(
                    &mut actions,
                    r.as_raw_fd(),
                    0,
                ))?,
                None => check(libc::posix_spawn_file_actions_addopen(
                    &mut actions,
                    0,
                    dev_null.as_ptr(),
                    libc::O_RDONLY,
                    0,
                ))?,
            }
            check(libc::posix_spawn_file_actions_adddup2(
                &mut actions,
                write_end,
                1,
            ))?;
            match &err_writer {
                Some(w) => check(libc::posix_spawn_file_actions_adddup2(
                    &mut actions,
                    w.as_raw_fd(),
                    2,
                ))?,
                None => check(libc::posix_spawn_file_actions_addopen(
                    &mut actions,
                    2,
                    dev_null.as_ptr(),
                    libc::O_WRONLY,
                    0,
                ))?,
            }
            let root = match place.cwd {
                Some(dir) => CString::new(dir.as_os_str().as_bytes())
                    .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "octet nul"))?,
                None => cstring("/")?,
            };
            add_chdir(&mut actions, &root)?;
            let mut pid: libc::pid_t = 0;
            check(libc::posix_spawn(
                &mut pid,
                program.as_ptr(),
                &actions,
                &attrs,
                argv.as_ptr(),
                envp.as_ptr(),
            ))?;
            Ok(pid)
        })();
        libc::posix_spawn_file_actions_destroy(&mut actions);
        libc::posix_spawnattr_destroy(&mut attrs);
        result
    };
    drop(writer_guard);
    drop(err_writer);
    drop(stdin_pipe);
    let pid = spawned?;

    let deadline = Instant::now() + timeout;
    let mut stdout = Vec::new();
    let mut stderr = Vec::new();
    let stderr_max = place.stderr_max.unwrap_or(0);
    let mut buf = [0u8; 16 * 1024];
    let mut timed_out = false;
    let mut pfds = [
        libc::pollfd {
            fd: read_end,
            events: libc::POLLIN,
            revents: 0,
        },
        libc::pollfd {
            // A negative descriptor is ignored by `poll`.
            fd: err_reader
                .as_ref()
                .map_or(-1, std::os::fd::AsRawFd::as_raw_fd),
            events: libc::POLLIN,
            revents: 0,
        },
    ];
    // Reads what is there on the error pipe (non-blocking), keeping the beginning. `true`: it is closed.
    let drain_err = |file: &mut std::fs::File, out: &mut Vec<u8>, buf: &mut [u8]| -> bool {
        loop {
            match file.read(buf) {
                Ok(0) => return true,
                Ok(n) => {
                    if out.len() < stderr_max {
                        let take = n.min(stderr_max - out.len());
                        out.extend_from_slice(&buf[..take]);
                    }
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => return false,
                Err(_) => return true,
            }
        }
    };
    let slice_ms = if place.own_group { 100 } else { 1000 };
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            timed_out = true;
            break;
        }
        let rc = unsafe {
            libc::poll(
                pfds.as_mut_ptr(),
                2,
                left.as_millis().min(slice_ms) as libc::c_int,
            )
        };
        if rc == 0 {
            // The command ended while something it left behind holds the pipe: what it wrote is all there, read it and stop.
            if place.own_group && ended(pid) {
                while let Ok(n) = reader.read(&mut buf) {
                    if n == 0 {
                        break;
                    }
                    if stdout.len() < max_stdout {
                        let take = n.min(max_stdout - stdout.len());
                        stdout.extend_from_slice(&buf[..take]);
                    }
                }
                break;
            }
            continue;
        }
        if let Some(file) = err_reader.as_mut() {
            if pfds[1].revents != 0 && drain_err(file, &mut stderr, &mut buf) {
                err_reader = None;
                pfds[1].fd = -1;
            }
        }
        if pfds[0].revents == 0 {
            continue;
        }
        match reader.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                if stdout.len() < max_stdout {
                    let take = n.min(max_stdout - stdout.len());
                    stdout.extend_from_slice(&buf[..take]);
                }
            }
            Err(e)
                if e.kind() == io::ErrorKind::WouldBlock
                    || e.kind() == io::ErrorKind::Interrupted => {}
            Err(_) => break,
        }
    }
    if let Some(file) = err_reader.as_mut() {
        drain_err(file, &mut stderr, &mut buf);
    }
    if timed_out {
        unsafe { libc::kill(pid, libc::SIGKILL) };
    }
    if place.own_group {
        // What is left of its group: nothing the command started outlives the read. The command is not reaped yet, so its
        // group's number cannot have gone to anyone else.
        unsafe { libc::killpg(pid, libc::SIGKILL) };
    }
    // The output is closed: the process is finishing, or has just been killed. No zombie is left behind.
    let mut status = 0;
    let wait_end = Instant::now() + Duration::from_secs(2);
    let mut code = None;
    loop {
        let rc = unsafe { libc::waitpid(pid, &mut status, libc::WNOHANG) };
        if rc == pid {
            if libc::WIFEXITED(status) {
                code = Some(libc::WEXITSTATUS(status));
            }
            break;
        }
        if rc < 0 {
            break;
        }
        if Instant::now() > wait_end {
            unsafe { libc::kill(pid, libc::SIGKILL) };
            unsafe { libc::waitpid(pid, &mut status, 0) };
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    Ok(Captured {
        stdout,
        stderr,
        status: code,
        timed_out,
    })
}

/// Child process with three pipes. The descriptors returned are the only links with it.
pub struct Piped {
    pub pid: libc::pid_t,
    pub stdin: std::fs::File,
    pub stdout: std::fs::File,
    pub stderr: std::fs::File,
}

/// Runs `path` in `cwd`, arguments as an array, allow-listed environment, no descriptor inherited beyond the three
/// pipes. For short exchanges with a helper process: the engine writes to `stdin` and reads `stdout`.
pub fn spawn_piped(
    path: &Path,
    args: &[String],
    env: &[(String, String)],
    cwd: &Path,
) -> io::Result<Piped> {
    let program = CString::new(path.as_os_str().as_bytes())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "octet nul"))?;
    let mut argv_owned = vec![program.clone()];
    for a in args {
        argv_owned.push(cstring(a)?);
    }
    let mut argv: Vec<*mut libc::c_char> = argv_owned
        .iter()
        .map(|s| s.as_ptr() as *mut libc::c_char)
        .collect();
    argv.push(std::ptr::null_mut());
    let env_owned: Vec<CString> = env
        .iter()
        .map(|(k, v)| cstring(&format!("{k}={v}")))
        .collect::<io::Result<_>>()?;
    let mut envp: Vec<*mut libc::c_char> = env_owned
        .iter()
        .map(|s| s.as_ptr() as *mut libc::c_char)
        .collect();
    envp.push(std::ptr::null_mut());
    let cwd_c = CString::new(cwd.as_os_str().as_bytes())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "octet nul"))?;

    let mut fds = [[0 as libc::c_int; 2]; 3];
    for pair in &mut fds {
        if unsafe { libc::pipe(pair.as_mut_ptr()) } != 0 {
            return Err(io::Error::last_os_error());
        }
        unsafe {
            libc::fcntl(pair[0], libc::F_SETFD, libc::FD_CLOEXEC);
            libc::fcntl(pair[1], libc::F_SETFD, libc::FD_CLOEXEC);
        }
    }
    // fds[0]: the child's input (we write fds[0][1]); fds[1] and fds[2]: its output and its errors.
    let (child_in, ours_in) = (fds[0][0], fds[0][1]);
    let (ours_out, child_out) = (fds[1][0], fds[1][1]);
    let (ours_err, child_err) = (fds[2][0], fds[2][1]);
    let mut actions: libc::posix_spawn_file_actions_t = std::ptr::null_mut();
    let mut attrs: libc::posix_spawnattr_t = std::ptr::null_mut();
    let spawned = unsafe {
        check(libc::posix_spawn_file_actions_init(&mut actions))?;
        check(libc::posix_spawnattr_init(&mut attrs))?;
        let result = (|| -> io::Result<libc::pid_t> {
            let flags = libc::POSIX_SPAWN_CLOEXEC_DEFAULT
                | libc::POSIX_SPAWN_SETSIGDEF
                | libc::POSIX_SPAWN_SETSIGMASK;
            check(libc::posix_spawnattr_setflags(
                &mut attrs,
                flags as libc::c_short,
            ))?;
            let mut every: libc::sigset_t = std::mem::zeroed();
            libc::sigfillset(&mut every);
            check(libc::posix_spawnattr_setsigdefault(&mut attrs, &every))?;
            let mut none: libc::sigset_t = std::mem::zeroed();
            libc::sigemptyset(&mut none);
            check(libc::posix_spawnattr_setsigmask(&mut attrs, &none))?;
            check(libc::posix_spawn_file_actions_adddup2(
                &mut actions,
                child_in,
                0,
            ))?;
            check(libc::posix_spawn_file_actions_adddup2(
                &mut actions,
                child_out,
                1,
            ))?;
            check(libc::posix_spawn_file_actions_adddup2(
                &mut actions,
                child_err,
                2,
            ))?;
            add_chdir(&mut actions, &cwd_c)?;
            let mut pid: libc::pid_t = 0;
            check(libc::posix_spawn(
                &mut pid,
                program.as_ptr(),
                &actions,
                &attrs,
                argv.as_ptr(),
                envp.as_ptr(),
            ))?;
            Ok(pid)
        })();
        libc::posix_spawn_file_actions_destroy(&mut actions);
        libc::posix_spawnattr_destroy(&mut attrs);
        result
    };
    unsafe {
        libc::close(child_in);
        libc::close(child_out);
        libc::close(child_err);
    }
    match spawned {
        Ok(pid) => Ok(Piped {
            pid,
            stdin: unsafe { std::fs::File::from_raw_fd(ours_in) },
            stdout: unsafe { std::fs::File::from_raw_fd(ours_out) },
            stderr: unsafe { std::fs::File::from_raw_fd(ours_err) },
        }),
        Err(e) => {
            unsafe {
                libc::close(ours_in);
                libc::close(ours_out);
                libc::close(ours_err);
            }
            Err(e)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn child_does_not_inherit_ignored_signals() {
        // The engine ignores SIGTERM: without care, a `claude` launched by it would ignore it too.
        let previous = unsafe { libc::signal(libc::SIGTERM, libc::SIG_IGN) };
        let out = run_capture(
            Path::new("/bin/sh"),
            &["-c", "kill -TERM $$; echo encore-la"],
            &[],
            Duration::from_secs(5),
            1024,
        )
        .unwrap();
        unsafe { libc::signal(libc::SIGTERM, previous) };
        assert!(
            !String::from_utf8_lossy(&out.stdout).contains("encore-la"),
            "SIGTERM ignored by the child"
        );
    }

    #[test]
    fn error_output_and_working_folder_are_kept_only_when_asked() {
        let dir =
            std::env::temp_dir().join(format!("mt-spawn-{}", shelltown_core::ids::random_hex(6)));
        std::fs::create_dir_all(&dir).unwrap();
        let real = std::fs::canonicalize(&dir).unwrap();
        let script = "pwd; echo oops >&2; head -c 100000 /dev/zero | tr '\\0' e >&2; exit 3";
        let place = Place {
            cwd: Some(&real),
            stderr_max: Some(64),
            own_group: false,
        };
        let out = run_capture_in(
            Path::new("/bin/sh"),
            &["-c", script],
            &[],
            Duration::from_secs(5),
            4096,
            &place,
        )
        .unwrap();
        assert_eq!(out.status, Some(3));
        assert_eq!(
            String::from_utf8_lossy(&out.stdout).trim(),
            real.to_str().unwrap()
        );
        assert_eq!(out.stderr.len(), 64, "bounded");
        assert!(out.stderr.starts_with(b"oops\n"));
        // Without the option the error output goes nowhere and the folder is `/`.
        let plain = run_capture(
            Path::new("/bin/sh"),
            &["-c", "pwd; echo oops >&2"],
            &[],
            Duration::from_secs(5),
            4096,
        )
        .unwrap();
        assert_eq!(String::from_utf8_lossy(&plain.stdout).trim(), "/");
        assert!(plain.stderr.is_empty());
    }

    #[test]
    fn captures_stdout_and_status_with_arguments_as_an_array() {
        let out = run_capture(
            Path::new("/bin/echo"),
            &["un; touch /tmp/ne-doit-pas-exister", "$(id)"],
            &[],
            Duration::from_secs(5),
            4096,
        )
        .unwrap();
        assert_eq!(
            String::from_utf8_lossy(&out.stdout),
            "un; touch /tmp/ne-doit-pas-exister $(id)\n",
            "no shell interprets anything"
        );
        assert_eq!(out.status, Some(0));
        assert!(!out.timed_out);
        let failed = run_capture(
            Path::new("/usr/bin/false"),
            &[],
            &[],
            Duration::from_secs(5),
            16,
        )
        .unwrap();
        assert_eq!(failed.status, Some(1));
    }

    #[test]
    fn piped_child_reads_stdin_and_writes_stdout_in_its_directory() {
        use std::io::{Read, Write};
        let mut p = spawn_piped(
            Path::new("/bin/sh"),
            &["-c".to_string(), "read x; echo \"$x:$(pwd)\"".to_string()],
            &[("A".into(), "1".into())],
            Path::new("/tmp"),
        )
        .unwrap();
        p.stdin.write_all(b"salut\n").unwrap();
        drop(p.stdin);
        let mut out = String::new();
        p.stdout.read_to_string(&mut out).unwrap();
        let mut status = 0;
        unsafe { libc::waitpid(p.pid, &mut status, 0) };
        assert!(
            out.starts_with("salut:") && out.trim_end().ends_with("tmp"),
            "{out}"
        );
    }

    #[test]
    fn missing_program_is_an_error_not_a_panic() {
        assert!(run_capture(
            Path::new("/nulle/part"),
            &[],
            &[],
            Duration::from_secs(1),
            16
        )
        .is_err());
    }

    #[test]
    fn slow_program_is_killed_at_the_deadline() {
        let start = Instant::now();
        let out = run_capture(
            Path::new("/bin/sleep"),
            &["30"],
            &[],
            Duration::from_millis(100),
            16,
        )
        .unwrap();
        assert!(out.timed_out);
        assert_eq!(out.status, None);
        assert!(start.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn output_is_capped() {
        let out = run_capture(
            Path::new("/bin/sh"),
            &["-c", "yes | head -c 200000"],
            &[],
            Duration::from_secs(5),
            1000,
        )
        .unwrap();
        assert_eq!(out.stdout.len(), 1000);
    }

    #[test]
    fn environment_is_only_what_was_given() {
        std::env::set_var("SHELLTOWN_TEST_SECRET", "fuite");
        let out = run_capture(
            Path::new("/usr/bin/env"),
            &[],
            &[("A", "1")],
            Duration::from_secs(5),
            4096,
        )
        .unwrap();
        assert_eq!(String::from_utf8_lossy(&out.stdout), "A=1\n");
    }

    #[test]
    fn stdin_input_reaches_the_child_and_is_not_in_argv() {
        let out = run_capture_stdin(
            Path::new("/bin/cat"),
            &[],
            &[],
            Duration::from_secs(5),
            1024,
            b"secret-sur-stdin\n",
        )
        .unwrap();
        assert_eq!(out.stdout, b"secret-sur-stdin\n");
        // `ps` only shows the arguments: the input does not appear there.
        let out = run_capture_stdin(
            Path::new("/bin/sh"),
            &["-c", "ps -o args= -p $$; cat >/dev/null"],
            &[("PATH", "/bin:/usr/bin")],
            Duration::from_secs(5),
            1024,
            b"secret-sur-stdin\n",
        )
        .unwrap();
        assert!(!String::from_utf8_lossy(&out.stdout).contains("secret-sur-stdin"));
        assert!(run_capture_stdin(
            Path::new("/bin/cat"),
            &[],
            &[],
            Duration::from_secs(5),
            1024,
            &vec![b'x'; 5000]
        )
        .is_err());
    }
}
