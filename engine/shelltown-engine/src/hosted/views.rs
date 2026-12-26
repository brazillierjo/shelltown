//! The views of a hosted terminal: a subscription with its first frame (the output kept so far, so a view that opens late can
//! draw the screen), and a view's size, which the CLI is told.
use super::{clamp_grid, DEFAULT_COLS, DEFAULT_ROWS};
use crate::conn::ConnId;
use crate::engine::Engine;
use crate::requests::{not_found, ReqError, Res};
use crate::util::now_ms;
use shelltown_core::ids::random_hex;
use shelltown_core::label::Label;
use shelltown_core::protocol::*;

impl Engine {
    /// `terminal.resize` on a hosted terminal: the view's size, within what a pseudo-terminal takes.
    pub(crate) fn hosted_resize(
        &mut self,
        conn: ConnId,
        sub: &str,
        cols: u64,
        rows: u64,
    ) -> Res<()> {
        let sid = match self.terminal.subs.get(sub) {
            Some(s) if s.conn == conn => s.session.clone(),
            _ => return Err(not_found()),
        };
        if self.demo_hosted(&sid) {
            self.demo_hosted_resize(&sid, clamp_grid(cols, rows).0);
            return Ok(());
        }
        let h = self.hosted.procs.get_mut(&sid).ok_or_else(|| {
            ReqError::because(
                ErrorCode::CapabilityDenied,
                Some(Label::new("cap.terminal.not_hosted")),
            )
        })?;
        let (cols, rows) = clamp_grid(cols, rows);
        if h.screen.size() == (rows as usize, cols as usize) {
            // The same size: the CLI is made to draw everything again.
            h.force_redraw(now_ms());
        } else {
            // A real change: the CLI draws again by itself.
            h.redraw = None;
            h.screen.resize(rows as usize, cols as usize);
            h.handle.resize(rows, cols);
        }
        Ok(())
    }

    /// `terminal.subscribe` on a running hosted session: the live screen, writable. The output kept so far goes out as the
    /// first frame, so a view that opens late can draw the screen.
    pub(crate) fn hosted_subscribe(
        &mut self,
        conn: ConnId,
        sid: &str,
        size: Option<(u64, u64)>,
    ) -> TerminalSubscribeResult {
        let id = format!("sub_{}", random_hex(8));
        self.terminal.subs.insert(
            id.clone(),
            crate::terminal::TermSub {
                conn,
                session: sid.to_string(),
                n: 0,
                missed: false,
            },
        );
        self.terminal.snapshots.push(id.clone());
        let (rows, cols) = match self.hosted.procs.get_mut(sid) {
            Some(h) => {
                if let Some((cols, rows)) = size {
                    let (cols, rows) = clamp_grid(cols, rows);
                    h.screen.resize(rows as usize, cols as usize);
                }
                // A late view replays a bounded stream, which may start mid-screen, and a full-screen CLI (Claude Code's
                // `tui: fullscreen`) then only draws what changes: it is made to draw everything again.
                h.force_redraw(now_ms());
                h.screen.size()
            }
            // A simulated screen: drawn for the columns of the view, from its first frame.
            None => match size.map(|(cols, rows)| clamp_grid(cols, rows)) {
                Some((cols, rows)) => {
                    self.hosted.demo_cols.insert(sid.to_string(), cols);
                    (rows as usize, cols as usize)
                }
                None => (DEFAULT_ROWS as usize, DEFAULT_COLS as usize),
            },
        };
        TerminalSubscribeResult {
            subscription_id: id,
            level: TerminalLevel::LiveScreen,
            read_only: false,
            notice: Some(Label::new("term.hosted")),
            grid: Some(TerminalSubscribeResultGrid {
                cols: cols as u64,
                rows: rows as u64,
            }),
            last_frame: 0,
        }
    }

    /// The first frame of the views that just subscribed (a hosted CLI's, a dock shell's, a simulated one's): the output kept.
    pub(super) fn terminal_send_snapshots(&mut self) {
        for id in std::mem::take(&mut self.terminal.snapshots) {
            let Some(sid) = self.terminal.subs.get(&id).map(|s| s.session.clone()) else {
                continue;
            };
            // The modes the kept bytes no longer set (alternate screen, bracketed paste…), then those bytes.
            let ring = match self.hosted.procs.get(&sid) {
                Some(h) => h.ring.replay(),
                None => self
                    .shell_replay(&sid)
                    .unwrap_or_else(|| self.demo_screen(&sid)),
            };
            if !ring.is_empty() {
                self.send_screen_frame(&id, &ring);
            }
        }
    }
}
