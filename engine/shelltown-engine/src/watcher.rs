//! File, process and signal events, through kqueue. Nothing is polled in a loop: at rest, the engine
//! sleeps.
use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use tokio::io::unix::AsyncFd;
use tokio::io::Interest;

/// What happened.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WatchKind {
    /// File or folder changed. `gone`: deleted or renamed.
    File {
        gone: bool,
    },
    ProcessExit,
    Signal,
}

/// Event received.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WatchEvent {
    pub token: u64,
    pub kind: WatchKind,
}

/// kqueue queue, set on the tokio loop.
pub struct Watcher {
    kq: AsyncFd<OwnedFd>,
}

fn zero_timeout() -> libc::timespec {
    libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    }
}

impl Watcher {
    pub fn new() -> io::Result<Watcher> {
        let fd = unsafe { libc::kqueue() };
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        unsafe {
            libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC);
            libc::fcntl(fd, libc::F_SETFL, libc::O_NONBLOCK);
        }
        let owned = unsafe { OwnedFd::from_raw_fd(fd) };
        // SAFETY: `OwnedFd` keeps this descriptor open and the same one as long as the `AsyncFd` lives.
        let kq = unsafe { AsyncFd::register_with_interest(owned, Interest::READABLE) }
            .map_err(|e| e.into_parts().1)?;
        Ok(Watcher { kq })
    }

    fn change(
        &self,
        ident: usize,
        filter: i16,
        flags: u16,
        fflags: u32,
        token: u64,
    ) -> io::Result<()> {
        let mut event: libc::kevent = unsafe { std::mem::zeroed() };
        event.ident = ident;
        event.filter = filter;
        event.flags = flags;
        event.fflags = fflags;
        event.udata = token as *mut libc::c_void;
        let timeout = zero_timeout();
        let rc = unsafe {
            libc::kevent(
                self.kq.get_ref().as_raw_fd(),
                &event,
                1,
                std::ptr::null_mut(),
                0,
                &timeout,
            )
        };
        if rc < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    /// Watches a file or folder descriptor. Closing the descriptor removes the watch.
    pub fn watch_file(&self, fd: RawFd, token: u64) -> io::Result<()> {
        let fflags = libc::NOTE_WRITE
            | libc::NOTE_EXTEND
            | libc::NOTE_DELETE
            | libc::NOTE_RENAME
            | libc::NOTE_REVOKE
            | libc::NOTE_ATTRIB;
        self.change(
            fd as usize,
            libc::EVFILT_VNODE,
            libc::EV_ADD | libc::EV_CLEAR,
            fflags,
            token,
        )
    }

    /// Notifies when this process ends. `ESRCH` if it no longer exists.
    pub fn watch_process(&self, pid: i32, token: u64) -> io::Result<()> {
        self.change(
            pid as usize,
            libc::EVFILT_PROC,
            libc::EV_ADD | libc::EV_ONESHOT,
            libc::NOTE_EXIT,
            token,
        )
    }

    /// Notifies when this signal is received. It must be ignored otherwise (`SIG_IGN`).
    pub fn watch_signal(&self, signal: i32, token: u64) -> io::Result<()> {
        self.change(signal as usize, libc::EVFILT_SIGNAL, libc::EV_ADD, 0, token)
    }

    /// Waits for at least one event.
    pub async fn wait(&self) -> io::Result<Vec<WatchEvent>> {
        loop {
            let mut guard = self.kq.readable().await?;
            let mut raw: [libc::kevent; 64] = unsafe { std::mem::zeroed() };
            let timeout = zero_timeout();
            let n = unsafe {
                libc::kevent(
                    self.kq.get_ref().as_raw_fd(),
                    std::ptr::null(),
                    0,
                    raw.as_mut_ptr(),
                    raw.len() as libc::c_int,
                    &timeout,
                )
            };
            if n < 0 {
                let error = io::Error::last_os_error();
                if error.kind() == io::ErrorKind::Interrupted {
                    continue;
                }
                return Err(error);
            }
            if n == 0 {
                guard.clear_ready();
                continue;
            }
            let mut out = Vec::with_capacity(n as usize);
            for event in &raw[..n as usize] {
                let kind = match event.filter {
                    libc::EVFILT_VNODE => WatchKind::File {
                        gone: event.fflags
                            & (libc::NOTE_DELETE | libc::NOTE_RENAME | libc::NOTE_REVOKE)
                            != 0,
                    },
                    libc::EVFILT_PROC => WatchKind::ProcessExit,
                    libc::EVFILT_SIGNAL => WatchKind::Signal,
                    _ => continue,
                };
                if event.flags & libc::EV_ERROR != 0 {
                    continue;
                }
                out.push(WatchEvent {
                    token: event.udata as u64,
                    kind,
                });
            }
            if !out.is_empty() {
                return Ok(out);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::os::fd::AsRawFd;
    use std::time::Duration;

    fn rt() -> tokio::runtime::Runtime {
        tokio::runtime::Builder::new_current_thread()
            .enable_io()
            .enable_time()
            .build()
            .unwrap()
    }

    fn temp(name: &str) -> std::path::PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!("mt-watch-{name}-{}-{nanos}", std::process::id()))
    }

    async fn next(w: &Watcher) -> Vec<WatchEvent> {
        tokio::time::timeout(Duration::from_secs(5), w.wait())
            .await
            .expect("no event")
            .unwrap()
    }

    #[test]
    fn append_to_a_file_wakes_with_its_token_and_only_once_per_change() {
        rt().block_on(async {
            let path = temp("file");
            let mut writer = std::fs::File::create(&path).unwrap();
            let reader = std::fs::File::open(&path).unwrap();
            let w = Watcher::new().unwrap();
            w.watch_file(reader.as_raw_fd(), 7).unwrap();
            writer.write_all(b"x").unwrap();
            let events = next(&w).await;
            assert_eq!(
                events[0],
                WatchEvent {
                    token: 7,
                    kind: WatchKind::File { gone: false }
                }
            );
            // Nothing more without a change: no wake-up in a loop.
            assert!(tokio::time::timeout(Duration::from_millis(100), w.wait())
                .await
                .is_err());
            writer.write_all(b"y").unwrap();
            assert_eq!(next(&w).await[0].token, 7);
            std::fs::remove_file(&path).unwrap();
            assert_eq!(next(&w).await[0].kind, WatchKind::File { gone: true });
        });
    }

    #[test]
    fn directory_entry_added_wakes_the_directory_watch() {
        rt().block_on(async {
            let dir = temp("folder");
            std::fs::create_dir_all(&dir).unwrap();
            let handle = std::fs::File::open(&dir).unwrap();
            let w = Watcher::new().unwrap();
            w.watch_file(handle.as_raw_fd(), 9).unwrap();
            std::fs::write(dir.join("new"), b"").unwrap();
            assert_eq!(next(&w).await[0].token, 9);
            std::fs::remove_dir_all(&dir).unwrap();
        });
    }

    #[test]
    fn process_exit_is_seen_even_after_sigkill() {
        rt().block_on(async {
            let mut child = std::process::Command::new("/bin/sleep")
                .arg("60")
                .spawn()
                .unwrap();
            let w = Watcher::new().unwrap();
            w.watch_process(child.id() as i32, 3).unwrap();
            child.kill().unwrap();
            assert_eq!(
                next(&w).await[0],
                WatchEvent {
                    token: 3,
                    kind: WatchKind::ProcessExit
                }
            );
            child.wait().unwrap();
            assert!(
                w.watch_process(9_999_999, 4).is_err(),
                "process already gone"
            );
        });
    }
}
