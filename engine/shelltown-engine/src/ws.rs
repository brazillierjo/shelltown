//! Development channel: WebSocket on 127.0.0.1, behind the `dev-ws` feature, absent from the final build.
//!
//! Safeguards: loopback only, exact `Host` (DNS rebinding), `Origin` in a list, random token checked in
//! `hello.auth`, no `local` right, no decision frame. One frame per message, no framing newline.
// The tungstenite handshake returns its errors by value (see its own note in `lib.rs`).
#![allow(clippy::result_large_err)]
use crate::conn::{ConnId, Inbound, Outbox};
use crate::engine::MAX_REQUEST_BYTES;
use std::cell::Cell;
use std::io::{self, ErrorKind, Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;
use tungstenite::handshake::server::{ErrorResponse, Request, Response};
use tungstenite::http::StatusCode;
use tungstenite::protocol::WebSocketConfig;
use tungstenite::{Error, HandshakeError, Message};

const MAX_CONNECTIONS: usize = 8;
const FIRST_CONN_ID: ConnId = 1 << 40;

/// Vite origins (`web/vite.config.ts`).
const DEFAULT_ORIGINS: [&str; 4] = [
    "http://127.0.0.1:5173",
    "http://127.0.0.1:4173",
    "http://localhost:5173",
    "http://localhost:4173",
];

struct NonBlocking(Rc<TcpStream>);

impl Read for NonBlocking {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.0.try_read(buf)
    }
}

impl Write for NonBlocking {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.try_write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Entry rule, kept separate so it can be tested without a network.
struct Gate {
    port: u16,
    origins: Vec<String>,
}

impl Gate {
    fn allows(&self, host: Option<&str>, origin: Option<&str>) -> bool {
        let host_ok = host.is_some_and(|h| {
            h == format!("127.0.0.1:{}", self.port) || h == format!("localhost:{}", self.port)
        });
        let origin_ok = origin.is_some_and(|o| self.origins.iter().any(|allowed| allowed == o));
        host_ok && origin_ok
    }
}

fn write_info(path: &PathBuf, port: u16, token: &str) -> io::Result<()> {
    // Created exclusively: the token never goes into a file prepared by someone else.
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open(path)?;
    file.write_all(
        serde_json::json!({"host": "127.0.0.1", "port": port, "token": token})
            .to_string()
            .as_bytes(),
    )
}

/// Opens the channel. Returns an error if the port is taken: the engine does not start halfway.
pub async fn start(
    port: u16,
    info: Option<PathBuf>,
    extra_origins: Vec<String>,
    token: String,
    tx: mpsc::Sender<Inbound>,
) -> Result<(), String> {
    let listener = TcpListener::bind(("127.0.0.1", port))
        .await
        .map_err(|e| e.to_string())?;
    let bound = listener.local_addr().map_err(|e| e.to_string())?.port();
    match &info {
        Some(path) => write_info(path, bound, &token).map_err(|e| e.to_string())?,
        None => eprintln!("shelltown-engine: dev_ws 127.0.0.1:{bound} token={token}"),
    }
    let mut origins: Vec<String> = DEFAULT_ORIGINS.iter().map(|o| (*o).to_string()).collect();
    origins.extend(extra_origins);
    tokio::task::spawn_local(accept_loop(
        listener,
        Rc::new(Gate {
            port: bound,
            origins,
        }),
        tx,
    ));
    Ok(())
}

async fn accept_loop(listener: TcpListener, gate: Rc<Gate>, tx: mpsc::Sender<Inbound>) {
    let open = Rc::new(Cell::new(0usize));
    let mut next = FIRST_CONN_ID;
    while let Ok((stream, _)) = listener.accept().await {
        if open.get() >= MAX_CONNECTIONS {
            continue;
        }
        let _ = stream.set_nodelay(true);
        let conn = next;
        next += 1;
        open.set(open.get() + 1);
        let (gate, tx, open) = (gate.clone(), tx.clone(), open.clone());
        tokio::task::spawn_local(async move {
            serve(stream, conn, gate, tx).await;
            open.set(open.get() - 1);
        });
    }
}

async fn serve(stream: TcpStream, conn: ConnId, gate: Rc<Gate>, tx: mpsc::Sender<Inbound>) {
    let stream = Rc::new(stream);
    let config = WebSocketConfig::default()
        .max_message_size(Some(MAX_REQUEST_BYTES as usize))
        .max_frame_size(Some(MAX_REQUEST_BYTES as usize));
    let check = move |request: &Request, response: Response| -> Result<Response, ErrorResponse> {
        let header = |name: &str| request.headers().get(name).and_then(|v| v.to_str().ok());
        if gate.allows(header("host"), header("origin")) {
            return Ok(response);
        }
        let mut refusal = ErrorResponse::new(None);
        *refusal.status_mut() = StatusCode::FORBIDDEN;
        Err(refusal)
    };
    let mut attempt =
        tungstenite::accept_hdr_with_config(NonBlocking(stream.clone()), check, Some(config));
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    let mut ws = loop {
        match attempt {
            Ok(ws) => break ws,
            Err(HandshakeError::Failure(_)) => return,
            Err(HandshakeError::Interrupted(middle)) => {
                if tokio::time::Instant::now() >= deadline {
                    return;
                }
                // Reading the request or writing the response: both are retried.
                tokio::select! {
                    _ = stream.readable() => {}
                    () = tokio::time::sleep(Duration::from_millis(10)) => {}
                }
                attempt = middle.handshake();
            }
        }
    };
    let outbox = Rc::new(Outbox::default());
    if tx
        .send(Inbound::WsOpened {
            conn,
            outbox: outbox.clone(),
        })
        .await
        .is_err()
    {
        return;
    }
    let mut flush_pending = false;
    'connection: loop {
        // Write what is waiting.
        let mut budget = 256 * 1024usize;
        let now = crate::util::now_ms();
        while budget > 0 {
            let Some(frame) = outbox.pop(now) else { break };
            budget = budget.saturating_sub(frame.len());
            outbox.add_sent(frame.len());
            match ws.write(Message::text(frame.to_string())) {
                Ok(()) => flush_pending = true,
                // The message is in tungstenite's buffer: `flush` will finish the job.
                Err(Error::Io(e)) if e.kind() == ErrorKind::WouldBlock => flush_pending = true,
                Err(_) => break 'connection,
            }
        }
        if flush_pending {
            match ws.flush() {
                Ok(()) => flush_pending = false,
                Err(Error::Io(e)) if e.kind() == ErrorKind::WouldBlock => {}
                Err(_) => break 'connection,
            }
        }
        if outbox.is_empty() && !flush_pending {
            if outbox.take_drain_wanted() {
                if tx.send(Inbound::Drained { conn }).await.is_err() {
                    break 'connection;
                }
                continue;
            }
            if outbox.is_closing() {
                let _ = ws.close(None);
                let _ = ws.flush();
                break 'connection;
            }
        }
        // Read what has arrived.
        loop {
            match ws.read() {
                Ok(Message::Text(text)) => {
                    if tx
                        .send(Inbound::Line {
                            conn,
                            line: text.as_bytes().to_vec(),
                        })
                        .await
                        .is_err()
                    {
                        break 'connection;
                    }
                }
                // The protocol does not speak binary: unreadable frame, counted as such.
                Ok(Message::Binary(_)) => {
                    if tx
                        .send(Inbound::Line {
                            conn,
                            line: vec![0],
                        })
                        .await
                        .is_err()
                    {
                        break 'connection;
                    }
                }
                Ok(Message::Close(_)) => break 'connection,
                Ok(_) => flush_pending = true,
                Err(Error::Io(e)) if e.kind() == ErrorKind::WouldBlock => break,
                Err(Error::Capacity(_)) => {
                    let _ = tx
                        .send(Inbound::TooLong {
                            conn,
                            bytes: MAX_REQUEST_BYTES as usize + 1,
                        })
                        .await;
                    break 'connection;
                }
                Err(_) => break 'connection,
            }
        }
        if !outbox.is_empty() && !flush_pending {
            tokio::task::yield_now().await;
            continue;
        }
        tokio::select! {
            ready = stream.readable() => {
                if ready.is_err() {
                    break 'connection;
                }
            }
            () = outbox.wait(), if !flush_pending => {}
            ready = stream.writable(), if flush_pending => {
                if ready.is_err() {
                    break 'connection;
                }
            }
        }
    }
    let _ = tx.send(Inbound::Closed { conn }).await;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_must_be_exact_and_origin_listed() {
        let gate = Gate {
            port: 4000,
            origins: vec!["http://127.0.0.1:5173".to_string()],
        };
        let origin = Some("http://127.0.0.1:5173");
        assert!(gate.allows(Some("127.0.0.1:4000"), origin));
        assert!(gate.allows(Some("localhost:4000"), origin));
        for host in [
            "evil.example:4000",
            "127.0.0.1",
            "127.0.0.1:4001",
            "127.0.0.1:4000.evil.example",
            "",
        ] {
            assert!(!gate.allows(Some(host), origin), "{host}");
        }
        assert!(!gate.allows(None, origin));
        for bad in [
            "http://evil.example",
            "null",
            "http://127.0.0.1:5173.evil.example",
            "https://127.0.0.1:5173",
            "",
        ] {
            assert!(!gate.allows(Some("127.0.0.1:4000"), Some(bad)), "{bad}");
        }
        assert!(
            !gate.allows(Some("127.0.0.1:4000"), None),
            "a browser always sends Origin"
        );
    }
}
