//! Terminal requests, routed to a hosted CLI or to a shell of the tools' dock by what the subscription belongs to.
use super::{bad_request, not_found, Res};
use crate::conn::ConnId;
use crate::engine::Engine;
use shelltown_core::protocol::*;

impl Engine {
    pub(super) fn h_terminal_subscribe(
        &mut self,
        conn: ConnId,
        p: TerminalSubscribeParams,
    ) -> Res<TerminalSubscribeResult> {
        let size = p.cols.zip(p.rows);
        match (p.session_id.as_deref(), p.shell_id.as_deref()) {
            (Some(sid), None) => self.terminal_subscribe(conn, sid, size),
            (None, Some(shell)) => self.shell_subscribe(conn, shell, size),
            _ => Err(bad_request()),
        }
    }

    pub(super) fn h_shell_open(
        &mut self,
        conn: ConnId,
        p: ShellOpenParams,
    ) -> Res<ShellOpenResult> {
        self.shell_open(conn, &p.project_id)
    }

    pub(super) fn h_shell_close(
        &mut self,
        conn: ConnId,
        p: ShellCloseParams,
    ) -> Res<ShellCloseResult> {
        self.shell_close(conn, &p.shell_id)?;
        Ok(ShellCloseResult::default())
    }

    pub(super) fn h_terminal_input(
        &mut self,
        conn: ConnId,
        p: TerminalInputParams,
    ) -> Res<TerminalInputResult> {
        match self.terminal_owner(conn, &p.subscription_id) {
            Some(id) if crate::shell::is_shell(&id) => self.shell_input(&id, &p.data),
            _ => self.hosted_input(conn, &p.subscription_id, &p.data),
        }
    }

    pub(super) fn h_terminal_attach(
        &mut self,
        conn: ConnId,
        p: TerminalAttachParams,
    ) -> Res<TerminalAttachResult> {
        match self.terminal_owner(conn, &p.subscription_id) {
            // A dock shell takes no image: it is no agent's input box.
            Some(id) if crate::shell::is_shell(&id) => {
                Err(crate::handover::denied("cap.attach.no_prompt"))
            }
            _ => self.hosted_attach(conn, &p.subscription_id, &p.attachments),
        }
    }

    pub(super) fn h_terminal_resize(
        &mut self,
        conn: ConnId,
        p: TerminalResizeParams,
    ) -> Res<TerminalResizeResult> {
        match self.terminal_owner(conn, &p.subscription_id) {
            Some(id) if crate::shell::is_shell(&id) => self.shell_resize(&id, p.cols, p.rows)?,
            _ => self.hosted_resize(conn, &p.subscription_id, p.cols, p.rows)?,
        }
        Ok(TerminalResizeResult::default())
    }

    pub(super) fn h_terminal_unsubscribe(
        &mut self,
        conn: ConnId,
        p: TerminalUnsubscribeParams,
    ) -> Res<TerminalUnsubscribeResult> {
        if self
            .terminal
            .subs
            .get(&p.subscription_id)
            .is_none_or(|s| s.conn != conn)
            || !self.terminal_unsubscribe(&p.subscription_id)
        {
            return Err(not_found());
        }
        Ok(TerminalUnsubscribeResult::default())
    }
}
