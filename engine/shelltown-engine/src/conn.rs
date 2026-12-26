//! Client channel connections: bounded outgoing queue, line framing, read and write tasks on an inherited socket.
//! The engine only sees lines.
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;
use tokio::net::UnixStream;
use tokio::sync::{mpsc, Notify};

pub type ConnId = u64;

/// What a connection task tells the engine.
#[derive(Debug)]
pub enum Inbound {
    Line {
        conn: ConnId,
        line: Vec<u8>,
    },
    TooLong {
        conn: ConnId,
        bytes: usize,
    },
    Closed {
        conn: ConnId,
    },
    /// The outgoing queue has just emptied, and the engine had asked for that.
    Drained {
        conn: ConnId,
    },
    #[cfg(feature = "dev-ws")]
    WsOpened {
        conn: ConnId,
        outbox: Rc<Outbox>,
    },
}

/// Outgoing queue of a connection. A slow connection never slows down the others.
#[derive(Debug, Default)]
pub struct Outbox {
    queue: RefCell<VecDeque<Rc<str>>>,
    queued_bytes: Cell<usize>,
    sent_bytes: Cell<u64>,
    oldest_at: Cell<u64>,
    closing: Cell<bool>,
    drain_wanted: Cell<bool>,
    notify: Notify,
}

impl Outbox {
    pub fn push(&self, frame: Rc<str>, now: u64) {
        let mut queue = self.queue.borrow_mut();
        if queue.is_empty() {
            self.oldest_at.set(now);
        }
        self.queued_bytes
            .set(self.queued_bytes.get() + frame.len() + 1);
        queue.push_back(frame);
        drop(queue);
        self.notify.notify_one();
    }

    /// Takes the frames to write.
    pub fn pop(&self, now: u64) -> Option<Rc<str>> {
        let mut queue = self.queue.borrow_mut();
        let frame = queue.pop_front()?;
        self.queued_bytes
            .set(self.queued_bytes.get().saturating_sub(frame.len() + 1));
        self.oldest_at.set(now);
        Some(frame)
    }

    pub fn clear(&self) {
        self.queue.borrow_mut().clear();
        self.queued_bytes.set(0);
    }

    pub fn queued_bytes(&self) -> usize {
        self.queued_bytes.get()
    }

    pub fn queued_frames(&self) -> usize {
        self.queue.borrow().len()
    }

    pub fn sent_bytes(&self) -> u64 {
        self.sent_bytes.get()
    }

    pub fn add_sent(&self, bytes: usize) {
        self.sent_bytes.set(self.sent_bytes.get() + bytes as u64);
    }

    /// Age of the oldest queued frame, in milliseconds.
    pub fn oldest_age(&self, now: u64) -> u64 {
        if self.queue.borrow().is_empty() {
            0
        } else {
            now.saturating_sub(self.oldest_at.get())
        }
    }

    pub fn is_empty(&self) -> bool {
        self.queue.borrow().is_empty()
    }

    /// Ends the connection once the queue is drained.
    pub fn close(&self) {
        self.closing.set(true);
        self.notify.notify_one();
    }

    pub fn is_closing(&self) -> bool {
        self.closing.get()
    }

    pub fn want_drain(&self) {
        self.drain_wanted.set(true);
        self.notify.notify_one();
    }

    pub fn take_drain_wanted(&self) -> bool {
        self.drain_wanted.replace(false)
    }

    pub async fn wait(&self) {
        self.notify.notified().await;
    }
}

/// Splits a byte stream into bounded lines. Past the bound: a single error per line, and the memory is released.
#[derive(Debug)]
pub struct LineFramer {
    buf: Vec<u8>,
    max: usize,
    skipped: Option<usize>,
}

/// What the framing produces.
#[derive(Debug, PartialEq, Eq)]
pub enum Framed<'a> {
    Line(&'a [u8]),
    TooLong(usize),
}

impl LineFramer {
    pub fn new(max: usize) -> LineFramer {
        LineFramer {
            buf: Vec::new(),
            max,
            skipped: None,
        }
    }

    pub fn feed(&mut self, data: &[u8], out: &mut dyn FnMut(Framed<'_>)) {
        let mut start = 0;
        for (i, b) in data.iter().enumerate() {
            if *b != b'\n' {
                continue;
            }
            match self.skipped.take() {
                Some(seen) => out(Framed::TooLong(seen + i - start)),
                None => {
                    if self.buf.is_empty() {
                        Self::deliver(&data[start..i], self.max, out);
                    } else {
                        self.buf.extend_from_slice(&data[start..i]);
                        let joined = std::mem::take(&mut self.buf);
                        Self::deliver(&joined, self.max, out);
                        self.buf = joined;
                        self.buf.clear();
                        if self.buf.capacity() > self.max {
                            self.buf = Vec::new();
                        }
                    }
                }
            }
            start = i + 1;
        }
        let rest = &data[start..];
        if rest.is_empty() {
            return;
        }
        if let Some(seen) = &mut self.skipped {
            *seen += rest.len();
        } else if self.buf.len() + rest.len() > self.max {
            self.skipped = Some(self.buf.len() + rest.len());
            self.buf = Vec::new();
        } else {
            self.buf.extend_from_slice(rest);
        }
    }

    fn deliver(line: &[u8], max: usize, out: &mut dyn FnMut(Framed<'_>)) {
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        if line.len() > max {
            out(Framed::TooLong(line.len()));
        } else if !line.is_empty() {
            out(Framed::Line(line));
        }
    }
}

/// Reads an inherited socket. Ends when it closes.
pub async fn unix_reader(
    stream: Rc<UnixStream>,
    conn: ConnId,
    max_line: usize,
    tx: mpsc::Sender<Inbound>,
) {
    let mut framer = LineFramer::new(max_line);
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        if stream.readable().await.is_err() {
            break;
        }
        match stream.try_read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                let mut pending = Vec::new();
                framer.feed(&buf[..n], &mut |f| match f {
                    Framed::Line(line) => pending.push(Inbound::Line {
                        conn,
                        line: line.to_vec(),
                    }),
                    Framed::TooLong(bytes) => pending.push(Inbound::TooLong { conn, bytes }),
                });
                for item in pending {
                    if tx.send(item).await.is_err() {
                        return;
                    }
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {}
            Err(_) => break,
        }
    }
    let _ = tx.send(Inbound::Closed { conn }).await;
}

/// Writes the outgoing queue. Batches frames to limit system calls.
pub async fn unix_writer(
    stream: Rc<UnixStream>,
    outbox: Rc<Outbox>,
    conn: ConnId,
    tx: mpsc::Sender<Inbound>,
) {
    let mut pending: Vec<u8> = Vec::new();
    let mut written = 0usize;
    loop {
        if written == pending.len() {
            pending.clear();
            written = 0;
            let now = crate::util::now_ms();
            while pending.len() < 256 * 1024 {
                match outbox.pop(now) {
                    Some(frame) => {
                        pending.extend_from_slice(frame.as_bytes());
                        pending.push(b'\n');
                    }
                    None => break,
                }
            }
            if pending.is_empty() {
                if outbox.take_drain_wanted() {
                    let _ = tx.send(Inbound::Drained { conn }).await;
                    continue;
                }
                if outbox.is_closing() {
                    // The client sees the end of the stream, and so does our reader.
                    unsafe {
                        libc::shutdown(std::os::fd::AsRawFd::as_raw_fd(&*stream), libc::SHUT_RDWR)
                    };
                    return;
                }
                outbox.wait().await;
                continue;
            }
        }
        if stream.writable().await.is_err() {
            return;
        }
        match stream.try_write(&pending[written..]) {
            Ok(n) => {
                written += n;
                outbox.add_sent(n);
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {}
            Err(_) => return,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(framer: &mut LineFramer, data: &[u8]) -> Vec<String> {
        let mut out = Vec::new();
        framer.feed(data, &mut |f| {
            out.push(match f {
                Framed::Line(l) => String::from_utf8_lossy(l).into_owned(),
                Framed::TooLong(n) => format!("TOO_LONG {n}"),
            });
        });
        out
    }

    #[test]
    fn lines_cut_anywhere_are_put_back_together() {
        let mut f = LineFramer::new(100);
        assert_eq!(run(&mut f, b"ab"), Vec::<String>::new());
        assert_eq!(run(&mut f, b"c\nde"), vec!["abc"]);
        assert_eq!(run(&mut f, b"\r\n\n\nf\n"), vec!["de", "f"]);
    }

    #[test]
    fn too_long_line_gives_one_error_with_its_size_and_the_next_line_passes() {
        let mut f = LineFramer::new(10);
        assert_eq!(run(&mut f, b"0123456789AB"), Vec::<String>::new());
        assert_eq!(run(&mut f, b"CD\nok\n"), vec!["TOO_LONG 14", "ok"]);
        assert_eq!(run(&mut f, &[b'x'; 50]), Vec::<String>::new());
        assert_eq!(run(&mut f, b"\n"), vec!["TOO_LONG 50"]);
        // Too long in one go, with its end in the same chunk.
        let mut one = vec![b'y'; 30];
        one.push(b'\n');
        assert_eq!(run(&mut f, &one), vec!["TOO_LONG 30"]);
    }

    #[test]
    fn outbox_counts_bytes_and_clears() {
        let o = Outbox::default();
        o.push(Rc::from("abc"), 10);
        o.push(Rc::from("de"), 20);
        assert_eq!(o.queued_bytes(), 7);
        assert_eq!(o.queued_frames(), 2);
        assert_eq!(o.oldest_age(30), 20);
        assert_eq!(&*o.pop(30).unwrap(), "abc");
        assert_eq!(o.queued_bytes(), 3);
        o.clear();
        assert_eq!(o.queued_bytes(), 0);
        assert!(o.pop(40).is_none());
        assert_eq!(o.oldest_age(50), 0);
    }
}
