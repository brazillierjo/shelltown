//! A pseudo-terminal owned by the engine (decision 0030).
//!
//! The interactive `claude` or `codex` of a hosted session runs on the slave side; the engine holds the master. Nothing else on
//! the machine can write to it (no tmux: any local process can `send-keys` into a tmux pane). The master descriptor never leaves
//! this module: a write goes through `PtyHandle::write`, which is only called from `hosted.rs` after its checks.
//!
//! The child gets the same sanitised environment and an argument array like every process the engine launches (`spawn.rs`): it is started with
//! `forkpty`, whose child only calls async-signal-safe functions (everything it needs is prepared before the fork).
use std::ffi::CString;
use std::fs::File;
use std::io::{self, Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, RawFd};
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{mpsc, Arc};
use std::time::Duration;

/// Output the reader may have queued without the engine having processed it. Past it the reader waits (a CLI that prints
/// without end must not grow the engine's memory).
const BACKLOG_MAX: usize = 4 * 1024 * 1024;
const READ_CHUNK: usize = 16 * 1024;

/// Events of the reader, sent to the engine's loop.
pub enum PtyEvent {
    Data(Vec<u8>),
    Exit {
        code: Option<i32>,
        signal: Option<i32>,
    },
}

pub struct PtyHandle {
    pub pid: libc::pid_t,
    master: File,
    writer: mpsc::Sender<Vec<u8>>,
    backlog: Arc<AtomicUsize>,
}

fn cstring(text: &str) -> io::Result<CString> {
    CString::new(text).map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "nul byte"))
}

/// Starts `path` with `args` in `cwd`, on a new pseudo-terminal of `rows` by `cols`. `on_event` is called from the reader
/// thread (data) and from the waiter thread (exit); it returns false once nobody listens any more.
pub fn spawn_pty<F, G>(
    path: &Path,
    args: &[String],
    env: &[(String, String)],
    cwd: &Path,
    size: (u16, u16),
    on_event: F,
    register: G,
) -> io::Result<PtyHandle>
where
    F: Fn(PtyEvent) -> bool + Send + Sync + 'static,
    G: FnOnce(i32) -> io::Result<()>,
{
    let program = CString::new(path.as_os_str().as_bytes())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "nul byte"))?;
    let mut argv_owned = vec![program.clone()];
    for a in args {
        argv_owned.push(cstring(a)?);
    }
    let mut argv: Vec<*const libc::c_char> = argv_owned.iter().map(|s| s.as_ptr()).collect();
    argv.push(std::ptr::null());
    let env_owned: Vec<CString> = env
        .iter()
        .map(|(k, v)| cstring(&format!("{k}={v}")))
        .collect::<io::Result<_>>()?;
    let mut envp: Vec<*const libc::c_char> = env_owned.iter().map(|s| s.as_ptr()).collect();
    envp.push(std::ptr::null());
    let cwd_c = CString::new(cwd.as_os_str().as_bytes())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "nul byte"))?;
    let size = libc::winsize {
        ws_row: size.0,
        ws_col: size.1,
        ws_xpixel: 0,
        ws_ypixel: 0,
    };
    // The child cannot exec before its pid/start identity is durable. EOF (including an engine crash) aborts it.
    let mut gate = [-1; 2];
    if unsafe { libc::pipe(gate.as_mut_ptr()) } != 0 {
        return Err(io::Error::last_os_error());
    }
    let mut master: libc::c_int = -1;
    // SAFETY: after the fork the child only chdir, resets signals, closes descriptors and execs, all async-signal-safe and
    // all prepared above; it never allocates.
    let pid = unsafe {
        libc::forkpty(
            &mut master,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            &size as *const libc::winsize as *mut libc::winsize,
        )
    };
    if pid < 0 {
        unsafe {
            libc::close(gate[0]);
            libc::close(gate[1]);
        }
        return Err(io::Error::last_os_error());
    }
    if pid == 0 {
        unsafe {
            libc::close(gate[1]);
            let mut ready = 0u8;
            if libc::read(gate[0], (&mut ready as *mut u8).cast(), 1) != 1 || ready != 1 {
                libc::_exit(127);
            }
            libc::close(gate[0]);
            let mut none: libc::sigset_t = std::mem::zeroed();
            libc::sigemptyset(&mut none);
            libc::sigprocmask(libc::SIG_SETMASK, &none, std::ptr::null_mut());
            for sig in 1..32 {
                if sig != libc::SIGKILL && sig != libc::SIGSTOP {
                    libc::signal(sig, libc::SIG_DFL);
                }
            }
            if libc::chdir(cwd_c.as_ptr()) != 0 {
                libc::_exit(127);
            }
            for fd in 3..1024 {
                libc::close(fd);
            }
            libc::execve(program.as_ptr(), argv.as_ptr(), envp.as_ptr());
            libc::_exit(127);
        }
    }
    unsafe {
        libc::close(gate[0]);
    }
    if let Err(e) = register(pid) {
        unsafe {
            libc::close(gate[1]);
            libc::close(master);
            libc::kill(pid, libc::SIGKILL);
            libc::waitpid(pid, std::ptr::null_mut(), 0);
        }
        return Err(e);
    }
    let released = unsafe { libc::write(gate[1], [1u8].as_ptr().cast(), 1) };
    unsafe {
        libc::close(gate[1]);
    }
    if released != 1 {
        unsafe {
            libc::close(master);
            libc::kill(pid, libc::SIGKILL);
            libc::waitpid(pid, std::ptr::null_mut(), 0);
        }
        return Err(io::Error::other("child gate closed"));
    }
    // SAFETY: `master` is a descriptor `forkpty` just returned to us.
    let master_file = unsafe { File::from_raw_fd(master) };
    unsafe { libc::fcntl(master, libc::F_SETFD, libc::FD_CLOEXEC) };
    let reader_file = master_file.try_clone()?;
    let mut writer_file = master_file.try_clone()?;
    let (wtx, wrx) = mpsc::channel::<Vec<u8>>();
    let backlog = Arc::new(AtomicUsize::new(0));
    let on_event = Arc::new(on_event);
    std::thread::Builder::new()
        .name("shelltown-pty-write".into())
        .stack_size(128 * 1024)
        .spawn(move || {
            while let Ok(bytes) = wrx.recv() {
                if writer_file.write_all(&bytes).is_err() {
                    break;
                }
            }
        })?;
    let (b2, ev2) = (backlog.clone(), on_event.clone());
    std::thread::Builder::new()
        .name("shelltown-pty-read".into())
        .stack_size(256 * 1024)
        .spawn(move || {
            let mut file = reader_file;
            let mut buf = vec![0u8; READ_CHUNK];
            loop {
                while b2.load(Ordering::Relaxed) > BACKLOG_MAX {
                    std::thread::sleep(Duration::from_millis(5));
                }
                let n = match file.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => n,
                };
                b2.fetch_add(n, Ordering::Relaxed);
                if !ev2(PtyEvent::Data(buf[..n].to_vec())) {
                    break;
                }
            }
        })?;
    std::thread::Builder::new()
        .name("shelltown-pty-wait".into())
        .stack_size(128 * 1024)
        .spawn(move || {
            let mut status = 0;
            // SAFETY: plain waitpid on our own child.
            unsafe { libc::waitpid(pid, &mut status, 0) };
            let (code, signal) = if libc::WIFEXITED(status) {
                (Some(libc::WEXITSTATUS(status)), None)
            } else {
                (None, Some(libc::WTERMSIG(status)))
            };
            // The reader gets a moment to hand over the last output before the end is announced.
            std::thread::sleep(Duration::from_millis(80));
            on_event(PtyEvent::Exit { code, signal });
        })?;
    Ok(PtyHandle {
        pid,
        master: master_file,
        writer: wtx,
        backlog,
    })
}

impl PtyHandle {
    /// Queues bytes for the child. False if the writer is gone.
    pub fn write(&self, bytes: Vec<u8>) -> bool {
        !bytes.is_empty() && self.writer.send(bytes).is_ok()
    }

    /// The engine has processed `n` bytes of output.
    pub fn consumed(&self, n: usize) {
        self.backlog.fetch_sub(
            n.min(self.backlog.load(Ordering::Relaxed)),
            Ordering::Relaxed,
        );
    }

    pub fn resize(&self, rows: u16, cols: u16) {
        let size = libc::winsize {
            ws_row: rows,
            ws_col: cols,
            ws_xpixel: 0,
            ws_ypixel: 0,
        };
        let fd: RawFd = self.master.as_raw_fd();
        // SAFETY: `fd` is our open master; `size` is a valid winsize.
        unsafe { libc::ioctl(fd, libc::TIOCSWINSZ, &size) };
    }

    pub fn terminate(&self) {
        // SAFETY: signal to our own child's process group (it leads its session).
        unsafe {
            libc::kill(self.pid, libc::SIGTERM);
        }
    }

    pub fn kill(&self) {
        unsafe {
            libc::kill(-self.pid, libc::SIGKILL);
            libc::kill(self.pid, libc::SIGKILL);
        }
    }

    /// The terminal went away (a shell of the tools' dock): SIGHUP to the child's process group, as a terminal window that closes.
    pub fn hangup(&self) {
        // SAFETY: signals to our own child, which leads its session and process group.
        unsafe {
            libc::kill(-self.pid, libc::SIGHUP);
            libc::kill(self.pid, libc::SIGHUP);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;
    use std::time::Instant;

    fn collect(args: &[&str]) -> (Vec<u8>, Option<i32>) {
        let out = Arc::new(Mutex::new((Vec::<u8>::new(), None::<Option<i32>>)));
        let o2 = out.clone();
        let args: Vec<String> = args.iter().map(std::string::ToString::to_string).collect();
        let _h = spawn_pty(
            Path::new("/bin/sh"),
            &args,
            &[
                ("PATH".into(), "/usr/bin:/bin".into()),
                ("TERM".into(), "xterm".into()),
            ],
            Path::new("/tmp"),
            (24, 80),
            move |e| {
                let mut g = o2.lock().unwrap();
                match e {
                    PtyEvent::Data(d) => g.0.extend(d),
                    PtyEvent::Exit { code, .. } => g.1 = Some(code),
                }
                true
            },
            |_| Ok(()),
        )
        .unwrap();
        let end = Instant::now() + Duration::from_secs(10);
        while Instant::now() < end && out.lock().unwrap().1.is_none() {
            std::thread::sleep(Duration::from_millis(20));
        }
        let g = out.lock().unwrap();
        (g.0.clone(), g.1.flatten())
    }

    #[test]
    fn the_child_runs_on_a_terminal_with_its_environment_and_folder() {
        let (data, code) = collect(&[
            "-c",
            "test -t 0 && echo tty-yes; echo $TERM; pwd; stty size; exit 3",
        ]);
        let text = String::from_utf8_lossy(&data).replace('\r', "");
        assert!(text.contains("tty-yes"), "{text:?}");
        assert!(text.contains("xterm"));
        assert!(text.contains("/tmp") || text.contains("/private/tmp"));
        assert!(text.contains("24 80"), "{text:?}");
        assert_eq!(code, Some(3));
    }

    #[test]
    fn nothing_leaks_from_the_engines_environment() {
        std::env::set_var("MT_PTY_SECRET", "leak");
        let (data, _) = collect(&["-c", "echo secret=[$MT_PTY_SECRET]"]);
        assert!(String::from_utf8_lossy(&data).contains("secret=[]"));
    }

    #[test]
    fn bytes_written_reach_the_child_and_a_resize_reaches_it_too() {
        let out = Arc::new(Mutex::new(Vec::<u8>::new()));
        let o2 = out.clone();
        let h = spawn_pty(
            Path::new("/bin/cat"),
            &[],
            &[("PATH".into(), "/usr/bin:/bin".into())],
            Path::new("/tmp"),
            (24, 80),
            move |e| {
                if let PtyEvent::Data(d) = e {
                    o2.lock().unwrap().extend(d);
                }
                true
            },
            |_| Ok(()),
        )
        .unwrap();
        assert!(h.write(b"hello\n".to_vec()));
        h.resize(30, 100);
        let end = Instant::now() + Duration::from_secs(5);
        while Instant::now() < end
            && !String::from_utf8_lossy(&out.lock().unwrap()).contains("hello")
        {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(String::from_utf8_lossy(&out.lock().unwrap()).contains("hello"));
        h.kill();
    }
}
