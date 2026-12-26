//! Connections of the client channel: accepted with the rights of their transport, closed or drained, who acts through
//! them, and the languages frames are rendered in.
use super::{Conn, Engine, Transport, ACTIVE, MAX_REQUEST_BYTES, PRINCIPAL};
use crate::conn::{unix_reader, unix_writer, ConnId, Outbox};
use crate::util::now_ms;
use shelltown_core::ids::random_hex;
use shelltown_core::label::Locale;
use shelltown_core::protocol::{Actor, ActorKind};
use std::collections::HashSet;
use std::os::fd::{FromRawFd, RawFd};
use std::rc::Rc;

impl Engine {
    /// Accepts an inherited socket.
    pub fn add_unix_client(&mut self, fd: RawFd, transport: Transport) -> Result<(), String> {
        let std_stream = unsafe { std::os::unix::net::UnixStream::from_raw_fd(fd) };
        std_stream
            .set_nonblocking(true)
            .map_err(|e| e.to_string())?;
        let stream = tokio::net::UnixStream::from_std(std_stream).map_err(|e| e.to_string())?;
        let stream = Rc::new(stream);
        let id = self.next_conn_id();
        let outbox = Rc::new(Outbox::default());
        self.register_conn(id, transport, outbox.clone());
        tokio::task::spawn_local(unix_reader(
            stream.clone(),
            id,
            MAX_REQUEST_BYTES as usize,
            self.inbound_tx.clone(),
        ));
        tokio::task::spawn_local(unix_writer(stream, outbox, id, self.inbound_tx.clone()));
        if transport == Transport::ClientFd {
            self.inherited_alive += 1;
        }
        Ok(())
    }

    pub fn next_conn_id(&mut self) -> ConnId {
        let id = self.next_conn;
        self.next_conn += 1;
        id
    }

    #[cfg(feature = "dev-ws")]
    pub fn inbound_sender(&self) -> tokio::sync::mpsc::Sender<crate::conn::Inbound> {
        self.inbound_tx.clone()
    }

    pub fn register_conn(&mut self, id: ConnId, transport: Transport, outbox: Rc<Outbox>) {
        let now = now_ms();
        self.conns.insert(
            id,
            Conn {
                id,
                wire_id: format!("con_{}", random_hex(8)),
                transport,
                outbox,
                ready: false,
                locale: Locale::En,
                scopes: transport.scopes(),
                client_kind: "other".to_string(),
                subscriptions: HashSet::new(),
                journal: HashSet::new(),
                hidden: false,
                stalled: false,
                sent_seq: 0,
                bad_frames: 0,
                tokens: 400.0,
                tokens_at: now,
            },
        );
    }

    pub(super) fn on_closed(&mut self, id: ConnId) {
        let Some(conn) = self.conns.remove(&id) else {
            return;
        };
        self.sync_locales();
        conn.outbox.close();
        if conn.transport == Transport::Notch {
            if let Some(decisions) = &self.decisions {
                decisions.helper_closed();
            }
        }
        self.terminal_conn_closed(id);
        self.shell_conn_closed(id);
        self.in_flight.retain(|(c, _), _| *c != id);
        // Its requests that wait for a process run are dropped: nobody reads their answer (`runs.rs`).
        self.drop_conn(id);
        if conn.transport == Transport::ClientFd {
            self.inherited_alive = self.inherited_alive.saturating_sub(1);
            // No host any more: the engine stops (Supervisor.swift closes the descriptor when it quits).
            if self.inherited_alive == 0 && self.o.dev_ws.is_none() {
                self.stopping = true;
            }
        }
    }

    pub(super) fn on_drained(&mut self, id: ConnId) {
        let Some(conn) = self.conns.get_mut(&id) else {
            return;
        };
        if conn.stalled {
            conn.stalled = false;
            self.catch_up(id, "sync.overflow");
            self.terminal_views_back(id);
        }
    }

    /// Who acts through a connection: the local principal, on that connection.
    pub(crate) fn actor_pub(&self, conn: ConnId) -> Actor {
        Actor {
            kind: ActorKind::Principal,
            principal_id: Some(PRINCIPAL.to_string()),
            connection_id: self.conns.get(&conn).map(|c| c.wire_id.clone()),
        }
    }

    /// The language of the running demo (English when there is none): demo texts are written once, in that language.
    pub(crate) fn demo_locale(&self) -> Locale {
        self.demo.as_ref().map_or(Locale::En, |d| d.run.locale)
    }

    /// The language of a connection (English if it is gone).
    pub(crate) fn conn_locale(&self, conn: ConnId) -> Locale {
        self.conns.get(&conn).map_or(Locale::En, |c| c.locale)
    }

    /// Tells `render_both` which languages to render: those of the open connections.
    pub(crate) fn sync_locales(&self) {
        let mask = self
            .conns
            .values()
            .fold(0u8, |m, c| m | (1 << c.locale.index()));
        ACTIVE.with(|a| a.set(mask));
    }
}
