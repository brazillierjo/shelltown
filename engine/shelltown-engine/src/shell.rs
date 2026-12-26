//! The terminal of the tools' dock: the person's own login shell, started on their gesture in the folder of a project, for what has
//! nothing to do with an agent (a build, git, a server). It comes with the three risks CONTRIBUTING.md
//! lists (Security rules): a key in the window attests for a second, the shell has the person's environment and rights, and a
//! prompt of theirs may run git in the project.
//!
//! Its screen goes through the same subscriptions and the same cleaned frames as a hosted CLI's (`hosted.rs`, `terminal.rs`), and
//! the engine answers its terminal queries the same way. Nothing reads its screen: every key written to it comes within a second of
//! an input the native host saw (`host.input`), whatever it shows. Four at most; it belongs to the connection that opened it and
//! ends with it, with its tab, with its own exit or with the engine; it is never restored. Not in the demo.
use crate::conn::ConnId;
use crate::engine::{Audience, Engine, Internal};
use crate::handover::denied;
use crate::hosted::{admit_input, clamp_grid, Redraw, RING_MAX};
use crate::pty::{spawn_pty, PtyEvent, PtyHandle};
use crate::requests::{not_found, ReqError, Res};
use crate::util::{log, now_ms};
use shelltown_core::ids::random_hex;
use shelltown_core::protocol::*;
use shelltown_core::termio::{
    filter_input, input_class, ReplayRing, StreamSanitizer, MAX_INPUT_BYTES,
};
use shelltown_core::vtscreen::Screen;
use std::collections::HashMap;
use std::path::PathBuf;

/// At most this many shells at a time.
pub const MAX_SHELLS: usize = 4;
/// A shell told to end and still running this long after is killed (it ignored SIGHUP, or something it runs holds on).
const END_GRACE_MS: u64 = 3_000;
/// The shell when the account's own is not one `/etc/shells` lists.
const FALLBACK_SHELL: &str = "/bin/zsh";

pub struct Shell {
    conn: ConnId,
    generation: u64,
    handle: PtyHandle,
    screen: Screen,
    /// The folder the shell started in: where a path on its screen is read from (issue #127).
    cwd: PathBuf,
    ring: ReplayRing,
    sanitizer: StreamSanitizer,
    input_window: (u64, usize),
    /// A redraw under way, for a view that subscribed late (a program on the alternate screen draws only what changes).
    redraw: Option<Redraw>,
    /// Told to end (SIGHUP), when: a shell still there `END_GRACE_MS` later is killed, so none outlives its tab.
    ending: Option<u64>,
}

#[derive(Default)]
pub struct ShellState {
    procs: HashMap<String, Shell>,
    next_generation: u64,
}

impl Shell {
    /// SIGHUP now, a kill `END_GRACE_MS` later if it is still there (`shells_settle`).
    fn end(&mut self, now: u64) {
        self.handle.hangup();
        self.ending.get_or_insert(now);
    }
}

/// A shell's identifier, as opposed to a session's: the subscriptions of both share one table.
pub fn is_shell(id: &str) -> bool {
    id.starts_with("shl_")
}

/// The account's login shell when `/etc/shells` lists it (an absolute path to an executable), otherwise `/bin/zsh`.
pub(crate) fn login_shell() -> PathBuf {
    // SAFETY: getpwuid returns a pointer to static storage or null; it is read at once, on the engine's thread.
    let own = unsafe {
        let pw = libc::getpwuid(libc::getuid());
        if pw.is_null() || (*pw).pw_shell.is_null() {
            None
        } else {
            std::ffi::CStr::from_ptr((*pw).pw_shell)
                .to_str()
                .ok()
                .map(str::to_string)
        }
    };
    let listed = std::fs::read_to_string("/etc/shells").unwrap_or_default();
    own.filter(|s| allowed_shell(s, &listed))
        .map_or_else(|| PathBuf::from(FALLBACK_SHELL), PathBuf::from)
}

/// Is `shell` an absolute path that `/etc/shells` (its text, `listed`) names, and an executable file?
fn allowed_shell(shell: &str, listed: &str) -> bool {
    use std::os::unix::fs::PermissionsExt;
    shell.starts_with('/')
        && !shell.chars().any(char::is_control)
        && listed
            .lines()
            .map(str::trim)
            .any(|l| !l.starts_with('#') && l == shell)
        && std::fs::metadata(shell)
            .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

impl Engine {
    /// `shell.open`: a login shell in the project's folder, right after an input the native host saw.
    pub(crate) fn shell_open(&mut self, conn: ConnId, project_id: &str) -> Res<ShellOpenResult> {
        if self.demo_project(Some(project_id)) {
            return Err(denied("cap.shell.demo"));
        }
        if !self.native_input_attests_gesture(now_ms()) {
            return Err(denied("cap.shell.unattested"));
        }
        if self.shells.procs.len() >= MAX_SHELLS {
            return Err(denied("cap.shell.limit"));
        }
        // A project whose folder went away (a temporary one, a disk unplugged) says so, rather than a bare failure.
        let gone = || denied("cap.shell.no_folder");
        let root = self
            .projects
            .get(project_id)
            .and_then(|x| x.root.clone())
            .ok_or_else(gone)?;
        let cwd = self.folder_checked(&root).map_err(|e| {
            if e.code == ErrorCode::NotFound {
                gone()
            } else {
                e
            }
        })?;
        let id = format!("shl_{}", random_hex(8));
        self.shells.next_generation += 1;
        let generation = self.shells.next_generation;
        let tx = self.internal_tx.clone();
        let sid = id.clone();
        let env = Self::terminal_env(self.session_env());
        let rows = crate::hosted::DEFAULT_ROWS;
        let cols = crate::hosted::DEFAULT_COLS;
        let handle = spawn_pty(
            &login_shell(),
            &["-l".to_string()],
            &env,
            &cwd,
            (rows, cols),
            move |event| {
                tx.send(Internal::Pty {
                    sid: sid.clone(),
                    generation,
                    event,
                })
                .is_ok()
            },
            |pid| {
                let started = crate::util::process_started_at(pid)
                    .ok_or_else(|| std::io::Error::other("child identity unavailable"))?;
                self.store
                    .child_put(pid, started)
                    .map_err(|_| std::io::Error::other("child identity not persisted"))
            },
        )
        .map_err(|e| {
            log("shell.open", &e.to_string());
            ReqError::new(ErrorCode::NotAvailable)
        })?;
        self.shells.procs.insert(
            id.clone(),
            Shell {
                conn,
                generation,
                handle,
                screen: Screen::new(rows as usize, cols as usize),
                cwd: cwd.clone(),
                ring: ReplayRing::new(RING_MAX),
                sanitizer: StreamSanitizer::default(),
                input_window: (now_ms(), 0),
                redraw: None,
                ending: None,
            },
        );
        Ok(ShellOpenResult { shell_id: id })
    }

    /// `shell.close`: SIGHUP to the shell's process group, as a terminal window that closes. `shell.closed` follows its exit.
    pub(crate) fn shell_close(&mut self, conn: ConnId, id: &str) -> Res<()> {
        match self.shells.procs.get_mut(id) {
            Some(s) if s.conn == conn => {
                s.end(now_ms());
                Ok(())
            }
            _ => Err(not_found()),
        }
    }

    /// `terminal.subscribe` with `shellId`: the live screen of a shell this connection opened.
    pub(crate) fn shell_subscribe(
        &mut self,
        conn: ConnId,
        id: &str,
        size: Option<(u64, u64)>,
    ) -> Res<TerminalSubscribeResult> {
        let shell = match self.shells.procs.get_mut(id) {
            Some(s) if s.conn == conn => s,
            _ => return Err(not_found()),
        };
        if let Some((cols, rows)) = size {
            let (cols, rows) = clamp_grid(cols, rows);
            shell.screen.resize(rows as usize, cols as usize);
        }
        // A late view replays a bounded stream: what runs in the shell (an editor, `top`) is made to draw everything again.
        if shell.redraw.is_none() {
            shell.redraw = Some(Redraw::start(&shell.handle, &shell.screen, now_ms()));
        }
        let (rows, cols) = shell.screen.size();
        let sub = format!("sub_{}", random_hex(8));
        self.terminal.subs.insert(
            sub.clone(),
            crate::terminal::TermSub {
                conn,
                session: id.to_string(),
                n: 0,
                missed: false,
            },
        );
        self.terminal.snapshots.push(sub.clone());
        Ok(TerminalSubscribeResult {
            subscription_id: sub,
            level: TerminalLevel::LiveScreen,
            read_only: false,
            notice: None,
            grid: Some(TerminalSubscribeResultGrid {
                cols: cols as u64,
                rows: rows as u64,
            }),
            last_frame: 0,
        })
    }

    /// What a view that opens on a shell draws first: the output kept so far (`terminal_send_snapshots`).
    pub(crate) fn shell_replay(&self, id: &str) -> Option<Vec<u8>> {
        self.shells.procs.get(id).map(|s| s.ring.replay())
    }

    /// A shell's redraw is under way: the loop comes back to give its size back.
    pub(crate) fn shells_redrawing(&self) -> bool {
        self.shells
            .procs
            .values()
            .any(|s| s.redraw.is_some() || s.ending.is_some())
    }

    /// The shells' sizes back, once what runs in them has seen the shorter one.
    pub(crate) fn shells_settle(&mut self, now: u64) {
        for s in self.shells.procs.values_mut() {
            if s.redraw
                .as_ref()
                .is_some_and(|r| r.settle(&s.handle, &s.screen, now))
            {
                s.redraw = None;
            }
            if s.ending
                .is_some_and(|at| now.saturating_sub(at) >= END_GRACE_MS)
            {
                s.handle.kill();
            }
        }
    }

    /// What a ⌘-click on a path needs from a shell (issue #127): the folder it started in and the rows now on its screen.
    pub(crate) fn shell_link_view(&self, id: &str) -> Option<(PathBuf, Vec<String>)> {
        let s = self.shells.procs.get(id)?;
        Some((s.cwd.clone(), s.screen.lines()))
    }

    /// `terminal.input` on a shell: what the keyboard and the mouse produced, within a second of an input the native host saw.
    pub(crate) fn shell_input(&mut self, id: &str, data: &str) -> Res<TerminalInputResult> {
        let now = now_ms();
        if data.len() > MAX_INPUT_BYTES {
            return Err(crate::requests::bad_request());
        }
        let (bytes, dropped) = filter_input(data.as_bytes());
        if !self.native_input_attests(input_class(&bytes), now) {
            return Err(denied("cap.terminal.unattested"));
        }
        let shell = self.shells.procs.get_mut(id).ok_or_else(not_found)?;
        if !admit_input(&mut shell.input_window, now, data.len()) {
            return Err(ReqError::new(ErrorCode::RateLimited));
        }
        let accepted = bytes.len();
        shell.handle.write(bytes);
        Ok(TerminalInputResult {
            accepted: accepted as u64,
            dropped: dropped as u64,
        })
    }

    /// `terminal.resize` on a shell: the pseudo-terminal takes the view's size; the same size again makes what runs in it redraw.
    pub(crate) fn shell_resize(&mut self, id: &str, cols: u64, rows: u64) -> Res<()> {
        let shell = self.shells.procs.get_mut(id).ok_or_else(not_found)?;
        let (cols, rows) = clamp_grid(cols, rows);
        if shell.screen.size() == (rows as usize, cols as usize) {
            if shell.redraw.is_none() {
                shell.redraw = Some(Redraw::start(&shell.handle, &shell.screen, now_ms()));
            }
        } else {
            shell.redraw = None;
            shell.screen.resize(rows as usize, cols as usize);
            shell.handle.resize(rows, cols);
        }
        Ok(())
    }

    /// Output or end of a shell's pseudo-terminal.
    pub(crate) fn shell_on_pty(&mut self, id: &str, generation: u64, event: PtyEvent) {
        match event {
            PtyEvent::Data(bytes) => {
                let Some(shell) = self.shells.procs.get_mut(id) else {
                    return;
                };
                if shell.generation != generation {
                    return;
                }
                shell.handle.consumed(bytes.len());
                if let Some(r) = shell.redraw.as_mut() {
                    r.output = true;
                }
                shell.screen.feed(&bytes);
                let replies = shell.screen.take_replies();
                if !replies.is_empty() {
                    shell.handle.write(replies);
                }
                let clean = shell.sanitizer.feed(&bytes);
                shell.ring.push(&clean);
                if !clean.is_empty() {
                    self.terminal_send_output(id, &clean);
                }
            }
            PtyEvent::Exit { .. } => {
                if self
                    .shells
                    .procs
                    .get(id)
                    .is_none_or(|s| s.generation != generation)
                {
                    return;
                }
                let Some(shell) = self.shells.procs.remove(id) else {
                    return;
                };
                let _ = self.store.child_delete(shell.handle.pid);
                self.terminal_close_views(id, "term.shell_ended");
                self.send_stream_firm(
                    "shell.closed",
                    Audience::Only(shell.conn),
                    &ShellClosedStream {
                        shell_id: id.to_string(),
                    },
                );
            }
        }
    }

    /// The connection that opened shells closed (the page went away): they end, like the windows of a terminal app that quits.
    pub(crate) fn shell_conn_closed(&mut self, conn: ConnId) {
        let now = now_ms();
        for s in self.shells.procs.values_mut().filter(|s| s.conn == conn) {
            s.end(now);
        }
    }

    /// The engine ends: every shell hears it now, and ends while the engine waits for its CLIs (`shutdown_shells` then).
    pub(crate) fn shells_hang_up(&self) {
        for s in self.shells.procs.values() {
            s.handle.hangup();
        }
    }

    /// End of the engine: no shell survives it.
    pub(crate) fn shutdown_shells(&mut self) {
        self.shells_hang_up();
        let end = std::time::Instant::now() + std::time::Duration::from_millis(1000);
        while std::time::Instant::now() < end
            && self
                .shells
                .procs
                .values()
                .any(|s| crate::util::process_exists(s.handle.pid))
        {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        for s in self.shells.procs.values() {
            if crate::util::process_exists(s.handle.pid) {
                s.handle.kill();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_listed_absolute_executable_is_a_login_shell() {
        let listed = "# List of acceptable shells\n/bin/bash\n/bin/zsh\n/bin/sh\n";
        assert!(allowed_shell("/bin/zsh", listed));
        assert!(!allowed_shell("/bin/zsh", "# /bin/zsh\n"));
        assert!(!allowed_shell("zsh", "zsh\n"));
        assert!(!allowed_shell("/usr/local/bin/fish", listed));
        assert!(!allowed_shell("/bin/zsh\u{7}", "/bin/zsh\u{7}\n"));
        assert!(!allowed_shell("/etc/shells", "/etc/shells\n"));
    }

    #[test]
    fn shell_identifiers_are_told_apart_from_sessions() {
        assert!(is_shell("shl_0123456789abcdef"));
        assert!(!is_shell("ses_0123456789abcdef"));
    }
}
