//! What may be written to a hosted CLI's pseudo-terminal (decision 0030, threat model F22).
//!
//! Two paths exist, and only these two:
//! - a **message** (the composer and every Shelltown feature that sends for the person) is one bracketed paste, then one Enter,
//!   built by `paste_message`. The text cannot carry an escape sequence, so it cannot end the paste early or press a key;
//! - **keystrokes** typed by the person in the terminal view go through `filter_input`, which keeps what a keyboard and a
//!   mouse produce and drops everything a terminal *answers* (cursor position, device attributes, colours, mode reports,
//!   clipboard and title replies). A page script, or a hostile program in the terminal's output that tricks the page's
//!   emulator into answering, can therefore not inject those.

/// Largest chunk of keystrokes accepted in one call.
pub const MAX_INPUT_BYTES: usize = 8 * 1024;

const PASTE_ON: &[u8] = b"\x1b[200~";
const PASTE_OFF: &[u8] = b"\x1b[201~";

/// The text of a message as a bracketed paste, with no Enter: control characters other than newline and tab are removed, line
/// ends become `\n`, so nothing in it can close the paste or act as a key. `None` if nothing is left.
///
/// A text that ends with a backslash gets one space after it: the CLI reads backslash + Enter as "continue on the next line", so
/// the Enter after the paste would never submit it. The comparison with the delivery evidence ignores that space (whitespace is
/// collapsed there).
pub fn paste_message(text: &str) -> Option<Vec<u8>> {
    let mut clean = clean_text(text);
    if clean.trim().is_empty() {
        return None;
    }
    if clean.ends_with('\\') {
        clean.push(' ');
    }
    let mut out = Vec::with_capacity(clean.len() + 12);
    out.extend_from_slice(PASTE_ON);
    out.extend_from_slice(clean.as_bytes());
    out.extend_from_slice(PASTE_OFF);
    Some(out)
}

fn clean_text(text: &str) -> String {
    let unified = text.replace("\r\n", "\n").replace('\r', "\n");
    unified
        .chars()
        .filter(|c| {
            *c == '\n' || *c == '\t' || !(c.is_control() || ('\u{80}'..='\u{9f}').contains(c))
        })
        .collect()
}

/// What the terminal view may type. Returns the bytes to write and how many bytes were dropped.
///
/// Kept: printable text, Enter, Tab, Backspace, Ctrl+letter, a lone Escape, Alt+key (`ESC` + printable), arrows, Home, End,
/// Insert, Delete, page keys, function keys (`CSI … ~`, `SS3`), Shift+Tab, focus reports, SGR mouse reports (`CSI < …
/// M|m`), `CSI u` keys, and a bracketed paste whose content is cleaned like a message.
/// Dropped: every other escape sequence, in particular all replies to terminal queries.
pub fn filter_input(data: &[u8]) -> (Vec<u8>, usize) {
    let mut out = Vec::with_capacity(data.len());
    let mut i = 0;
    let mut dropped = 0;
    while i < data.len() {
        let b = data[i];
        if b != 0x1b {
            if b == 0 {
                dropped += 1;
            } else {
                out.push(b);
            }
            i += 1;
            continue;
        }
        let rest = &data[i + 1..];
        match rest.first() {
            // A lone Escape (the last byte), or Alt+key.
            None => {
                out.push(0x1b);
                i += 1;
            }
            Some(b'[') => {
                let Some(end) = rest[1..].iter().position(|c| (0x40..=0x7e).contains(c)) else {
                    dropped += data.len() - i;
                    break;
                };
                let params = &rest[1..=end];
                let fin = rest[1 + end];
                let total = 2 + end + 1;
                let seq = &data[i..i + total];
                if params == b"200" && fin == b'~' {
                    // A paste from the page: keep its cleaned content between the markers.
                    let body = &data[i + total..];
                    let (content, used) = match find(body, PASTE_OFF) {
                        Some(at) => (&body[..at], at + PASTE_OFF.len()),
                        None => (body, body.len()),
                    };
                    let cleaned = clean_text(&String::from_utf8_lossy(content));
                    out.extend_from_slice(PASTE_ON);
                    out.extend_from_slice(cleaned.as_bytes());
                    out.extend_from_slice(PASTE_OFF);
                    dropped += content.len().saturating_sub(cleaned.len());
                    i += total + used;
                    continue;
                }
                if allowed_csi(params, fin) {
                    out.extend_from_slice(seq);
                } else {
                    dropped += seq.len();
                }
                i += total;
            }
            Some(b'O') => {
                // SS3: F1 to F4 and application-mode arrows, `ESC O <letter>`.
                match rest.get(1) {
                    Some(c) if c.is_ascii_uppercase() => {
                        out.extend_from_slice(&data[i..i + 3]);
                        i += 3;
                    }
                    _ => {
                        dropped += 2.min(data.len() - i);
                        i += 2;
                    }
                }
            }
            // OSC, DCS, APC, PM, SOS: strings a terminal answers with. Dropped up to their end.
            Some(b']' | b'P' | b'_' | b'^' | b'X') => {
                let mut j = i + 2;
                while j < data.len() {
                    if data[j] == 0x07 {
                        j += 1;
                        break;
                    }
                    if data[j] == 0x1b && data.get(j + 1) == Some(&b'\\') {
                        j += 2;
                        break;
                    }
                    j += 1;
                }
                dropped += j - i;
                i = j;
            }
            // Alt+key, a printable after Escape.
            Some(c) if (0x20..0x7f).contains(c) => {
                out.extend_from_slice(&data[i..i + 2]);
                i += 2;
            }
            // Escape followed by something else (a second Escape, a control byte): the Escape alone.
            Some(_) => {
                out.push(0x1b);
                i += 1;
            }
        }
    }
    (out, dropped)
}

fn allowed_csi(params: &[u8], fin: u8) -> bool {
    match params.first() {
        // `CSI ? … u` and `CSI ? … c` and `CSI > … c` are answers; `CSI < … M|m` is a mouse report.
        Some(b'<') => {
            matches!(fin, b'M' | b'm')
                && params[1..].iter().all(|b| b.is_ascii_digit() || *b == b';')
        }
        Some(b'?' | b'>' | b'=') => false,
        _ => {
            if !params.iter().all(|b| b.is_ascii_digit() || *b == b';') {
                return false;
            }
            match fin {
                // Arrows, Home, End, Shift+Tab, focus in and out.
                b'A' | b'B' | b'C' | b'D' | b'H' | b'F' | b'Z' => true,
                b'I' | b'O' => params.is_empty(),
                // Insert, Delete, page keys, function keys.
                b'~' => !params.is_empty(),
                // A key in the `CSI u` encoding.
                b'u' => !params.is_empty(),
                // `R` (cursor position report), `n`, `c`, `y`, `t`, `q`…: replies, never keys.
                _ => false,
            }
        }
    }
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

/// Cleans the byte stream a hosted CLI writes before it goes to a page that renders it (decision 0030, threat model F22).
///
/// Text, colours, cursor movement, erasing, scrolling and the few private modes a TUI needs (alternate screen, mouse reporting,
/// focus, bracketed paste, synchronized output, cursor visibility) pass. Everything the page's emulator would act on in a way the
/// person did not ask for is removed: OSC (clipboard `52`, title, hyperlinks `8`, colour queries), DCS, APC, PM, SOS, window
/// operations (`CSI t`), every query a terminal answers (device attributes, status and position reports, mode reports,
/// `ESC Z`, ENQ), and every control character except line feed, carriage return, tab and backspace. Sequences cut between two
/// chunks are held until they are complete.
#[derive(Debug, Default, Clone)]
pub struct StreamSanitizer {
    state: SState,
    buf: Vec<u8>,
    /// A `0xC2` was seen and held: with a byte in `0x80..=0x9f` it is a C1 control (8-bit CSI, OSC, DCS…), dropped.
    held_c2: bool,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum SState {
    #[default]
    Ground,
    Esc,
    /// `ESC (`, `ESC )`, `ESC #`, `ESC space`: one more byte follows.
    EscInter,
    Csi,
    /// OSC, DCS, APC, PM, SOS: dropped up to BEL or ST.
    Str,
    StrEsc,
}

const MAX_SEQ: usize = 64;
const KEPT_MODES: &[u32] = &[
    1, 7, 12, 25, 47, 1000, 1002, 1003, 1004, 1005, 1006, 1007, 1015, 1016, 1047, 1049, 2004, 2026,
];

impl StreamSanitizer {
    pub fn feed(&mut self, data: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(data.len());
        for &b in data {
            if self.state == SState::Ground && self.held_c2 {
                self.held_c2 = false;
                if (0x80..=0x9f).contains(&b) {
                    continue;
                }
                out.push(0xc2);
            }
            match self.state {
                SState::Ground => match b {
                    0xc2 => self.held_c2 = true,
                    0x1b => self.state = SState::Esc,
                    b'\n' | b'\r' | b'\t' | 0x08 => out.push(b),
                    0x00..=0x1f | 0x7f => {}
                    _ => out.push(b),
                },
                SState::Esc => {
                    self.state = SState::Ground;
                    match b {
                        b'[' => {
                            self.buf.clear();
                            self.state = SState::Csi;
                        }
                        b']' | b'P' | b'_' | b'^' | b'X' => self.state = SState::Str,
                        b'(' | b')' | b'#' | b' ' => {
                            self.buf.clear();
                            self.buf.push(b);
                            self.state = SState::EscInter;
                        }
                        b'7' | b'8' | b'=' | b'>' | b'M' | b'D' | b'E' | b'H' | b'c' => {
                            out.extend_from_slice(&[0x1b, b]);
                        }
                        0x1b => self.state = SState::Esc,
                        _ => {}
                    }
                }
                SState::EscInter => {
                    self.state = SState::Ground;
                    // Character sets and line attributes. `ESC space F/G` (C1 mode) are queries' neighbours: dropped.
                    if self.buf.first().is_some_and(|c| matches!(c, b'(' | b')'))
                        && (0x30..=0x7e).contains(&b)
                    {
                        out.extend_from_slice(&[0x1b, self.buf[0], b]);
                    }
                    self.buf.clear();
                }
                SState::Csi => match b {
                    0x20..=0x3f => {
                        if self.buf.len() < MAX_SEQ {
                            self.buf.push(b);
                        } else {
                            self.buf.clear();
                            self.state = SState::Ground;
                        }
                    }
                    0x40..=0x7e => {
                        self.state = SState::Ground;
                        if csi_allowed(&self.buf, b) {
                            out.extend_from_slice(&[0x1b, b'[']);
                            out.extend_from_slice(&self.buf);
                            out.push(b);
                        }
                        self.buf.clear();
                    }
                    0x1b => {
                        self.buf.clear();
                        self.state = SState::Esc;
                    }
                    0x18 | 0x1a => {
                        self.buf.clear();
                        self.state = SState::Ground;
                    }
                    _ => {}
                },
                SState::Str => match b {
                    0x07 | 0x18 | 0x1a => self.state = SState::Ground,
                    0x1b => self.state = SState::StrEsc,
                    _ => {}
                },
                SState::StrEsc => {
                    self.state = if b == b'\\' {
                        SState::Ground
                    } else {
                        SState::Str
                    };
                }
            }
        }
        out
    }
}

/// The private modes a cleaned stream has set, in the order it first touched them. A view that replays only the end of the stream
/// (`ReplayRing`) is first put back in the modes the lost beginning had set: alternate screen, application cursor keys, mouse
/// reporting, bracketed paste, focus, cursor visibility. Claude Code 2.1.292 sets its mouse modes again when it redraws, never the
/// alternate screen nor bracketed paste (seen on a pseudo-terminal). Synchronized output (`?2026`) is left out: it brackets one
/// frame, it is never a state to restore.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct ModeState {
    seen: Vec<(u32, bool)>,
}

const ALT_SCREEN_MODES: &[u32] = &[47, 1047, 1049];

impl ModeState {
    /// Reads the mode changes of `clean`: bytes that came out of `StreamSanitizer`, cut between two sequences.
    pub fn feed(&mut self, clean: &[u8]) {
        let mut rest = clean;
        while let Some(at) = find(rest, b"\x1b[?") {
            rest = &rest[at + 3..];
            let Some(end) = rest
                .iter()
                .position(|b| !(b.is_ascii_digit() || *b == b';'))
            else {
                return;
            };
            let on = match rest[end] {
                b'h' => true,
                b'l' => false,
                _ => continue,
            };
            for mode in rest[..end].split(|b| *b == b';') {
                let Some(mode) = std::str::from_utf8(mode).ok().and_then(|t| t.parse().ok()) else {
                    continue;
                };
                if mode == 2026 {
                    continue;
                }
                match self.seen.iter_mut().find(|(m, _)| *m == mode) {
                    Some(known) => known.1 = on,
                    None => self.seen.push((mode, on)),
                }
            }
        }
    }

    /// The sequences that set these modes again, the alternate screen first: entering it clears the screen.
    pub fn restore(&self) -> Vec<u8> {
        let alt = |m: &&(u32, bool)| ALT_SCREEN_MODES.contains(&m.0);
        let (first, then) = (
            self.seen.iter().filter(alt),
            self.seen.iter().filter(|m| !alt(m)),
        );
        first
            .chain(then)
            .flat_map(|(mode, on)| {
                format!("\x1b[?{mode}{}", if *on { 'h' } else { 'l' }).into_bytes()
            })
            .collect()
    }
}

/// The end of a cleaned stream, kept for a view that opens late: between `cap` and twice `cap` bytes, cut at a line or sequence
/// boundary, and the modes the part cut away had set.
#[derive(Debug, Clone)]
pub struct ReplayRing {
    bytes: Vec<u8>,
    before: ModeState,
    cap: usize,
}

impl ReplayRing {
    pub fn new(cap: usize) -> ReplayRing {
        ReplayRing {
            bytes: Vec::new(),
            before: ModeState::default(),
            cap,
        }
    }

    pub fn push(&mut self, clean: &[u8]) {
        self.bytes.extend_from_slice(clean);
        // Compacted once it holds twice the cap: amortized O(1) per chunk instead of a move of the whole ring.
        if self.bytes.len() > 2 * self.cap {
            let cut = self.bytes.len() - self.cap;
            // Start again at a line or sequence boundary, never inside one.
            let at = self.bytes[cut..]
                .iter()
                .position(|b| *b == b'\n' || *b == 0x1b)
                .map_or(cut, |i| cut + i);
            self.before.feed(&self.bytes[..at]);
            self.bytes.drain(..at);
        }
    }

    /// What a late view draws first: the modes of the part cut away, then the bytes kept. Empty when nothing was written yet.
    pub fn replay(&self) -> Vec<u8> {
        let mut out = self.before.restore();
        out.extend_from_slice(&self.bytes);
        out
    }
}

/// What a chunk of the page's input is made of, once `filter_input` has cleaned it: the native host says which kind of input it
/// saw (`host.input`), and each kind lets through only what it produces.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputClass {
    /// Only wheel reports (`CSI < 64..=127 ; x ; y M`): they scroll, they press nothing.
    Wheel,
    /// Only mouse reports, a button or a motion among them.
    Pointer,
    /// Anything else: keys, text, a paste.
    Keys,
}

pub fn input_class(filtered: &[u8]) -> InputClass {
    let mut class = InputClass::Wheel;
    let mut rest = filtered;
    if rest.is_empty() {
        return InputClass::Keys;
    }
    while !rest.is_empty() {
        let Some(body) = rest.strip_prefix(b"\x1b[<") else {
            return InputClass::Keys;
        };
        let Some(end) = body.iter().position(|b| matches!(b, b'M' | b'm')) else {
            return InputClass::Keys;
        };
        let mut fields = body[..end].split(|b| *b == b';').map(|f| {
            std::str::from_utf8(f)
                .ok()
                .and_then(|t| t.parse::<u32>().ok())
        });
        let (Some(Some(button)), Some(Some(_)), Some(Some(_)), None) =
            (fields.next(), fields.next(), fields.next(), fields.next())
        else {
            return InputClass::Keys;
        };
        if !((64..128).contains(&button) && body[end] == b'M') {
            class = InputClass::Pointer;
        }
        rest = &body[end + 1..];
    }
    class
}

fn csi_allowed(params: &[u8], fin: u8) -> bool {
    let (lead, body): (u8, &[u8]) = match params.first() {
        Some(c @ (b'?' | b'>' | b'<' | b'=')) => (*c, &params[1..]),
        _ => (0, params),
    };
    let inter = body.iter().any(|b| (0x20..=0x2f).contains(b));
    let digits_only = body
        .iter()
        .all(|b| b.is_ascii_digit() || *b == b';' || *b == b':');
    match (lead, fin) {
        // Colours and attributes, with or without a sub-parameter.
        (0, b'm') => digits_only,
        // A private mode: only the ones a TUI needs, nothing a terminal would report.
        (b'?', b'h' | b'l') => {
            digits_only
                && body.split(|b| *b == b';').all(|m| {
                    std::str::from_utf8(m)
                        .ok()
                        .and_then(|t| t.parse::<u32>().ok())
                        .is_some_and(|n| KEPT_MODES.contains(&n))
                })
        }
        // Cursor style (`CSI Ps SP q`).
        (0, b'q') => inter && body.last() == Some(&b' '),
        (0, b'h' | b'l') => body == b"4",
        (
            0,
            b'A'..=b'H'
            | b'J'
            | b'K'
            | b'L'
            | b'M'
            | b'P'
            | b'S'
            | b'T'
            | b'X'
            | b'@'
            | b'`'
            | b'a'
            | b'd'
            | b'e'
            | b'f'
            | b'r'
            | b's'
            | b'u'
            | b'Z',
        ) => digits_only && !inter,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_message_is_one_paste_with_its_lines_and_no_escape() {
        let p = paste_message("first\r\nsecond\n\tthird").unwrap();
        assert_eq!(p, b"\x1b[200~first\nsecond\n\tthird\x1b[201~");
    }

    #[test]
    fn a_message_cannot_close_the_paste_or_press_a_key() {
        let p = paste_message("a\x1b[201~\rb\x03c\u{85}d\x1b]52;c;x\x07").unwrap();
        let s = String::from_utf8(p).unwrap();
        let body = &s["\x1b[200~".len()..s.len() - "\x1b[201~".len()];
        assert!(!body.contains('\x1b') && !body.contains('\x03') && !body.contains('\u{85}'));
        assert_eq!(s.matches("\x1b[201~").count(), 1, "{s:?}");
        // A carriage return alone is a line end, never a key press.
        assert!(body.contains('\n'));
        assert!(!body.contains('\r'));
    }

    #[test]
    fn an_empty_message_is_nothing() {
        assert!(paste_message("").is_none());
        assert!(paste_message(" \n\x1b\t ").is_none());
    }

    #[test]
    fn a_trailing_backslash_cannot_swallow_the_enter() {
        let p = paste_message("open C:\\temp\\").unwrap();
        assert_eq!(&p[6..p.len() - 6], b"open C:\\temp\\ ");
        // Elsewhere a backslash stays as it is.
        let p = paste_message("a\\b").unwrap();
        assert_eq!(&p[6..p.len() - 6], b"a\\b");
    }

    #[test]
    fn a_leading_slash_bang_hash_or_at_goes_as_typed() {
        for t in ["/model", "!ls", "# note", "@file.rs"] {
            let p = paste_message(t).unwrap();
            assert_eq!(&p[6..p.len() - 6], t.as_bytes());
        }
    }

    #[test]
    fn keystrokes_pass() {
        let keys: &[&[u8]] = &[
            b"hello \xc3\xa9",
            b"\r",
            b"\x03",
            b"\x7f",
            b"\x1b",
            b"\x1bb",
            b"\x1b[A",
            b"\x1b[1;5C",
            b"\x1b[3~",
            b"\x1b[Z",
            b"\x1b[I",
            b"\x1b[O",
            b"\x1bOP",
            b"\x1b[<0;10;5M",
            b"\x1b[<0;10;5m",
            b"\x1b[97;5u",
            b"\x1b[5~",
        ];
        for k in keys {
            let (out, dropped) = filter_input(k);
            assert_eq!(&out, k, "{k:?}");
            assert_eq!(dropped, 0);
        }
    }

    #[test]
    fn terminal_replies_never_pass() {
        let replies: &[&[u8]] = &[
            b"\x1b[12;40R",
            b"\x1b[?62;c",
            b"\x1b[>0;276;0c",
            b"\x1b[0n",
            b"\x1b[?2026;0$y",
            b"\x1b[?0u",
            b"\x1b]10;rgb:e5e5/e5e5/e5e5\x1b\\",
            b"\x1b]11;rgb:1010/1010/1010\x07",
            b"\x1b]52;c;ZXZpbA==\x07",
            b"\x1bP1+r\x1b\\",
            b"\x1b[8;24;80t",
        ];
        for r in replies {
            let (out, dropped) = filter_input(r);
            assert!(out.is_empty(), "{r:?} -> {out:?}");
            assert_eq!(dropped, r.len());
        }
    }

    #[test]
    fn a_reply_between_keys_is_cut_out_and_the_keys_stay() {
        let (out, dropped) = filter_input(b"a\x1b[12;40Rb\x1b]11;rgb:0/0/0\x1b\\c");
        assert_eq!(out, b"abc");
        assert!(dropped > 0);
    }

    #[test]
    fn a_paste_from_the_page_is_cleaned_like_a_message() {
        let (out, _) = filter_input(b"\x1b[200~line1\nline2\x1b]52;c;x\x07\x1b[201~\r");
        assert_eq!(out, b"\x1b[200~line1\nline2]52;c;x\x1b[201~\r");
    }

    #[test]
    fn an_unterminated_sequence_is_dropped() {
        let (out, dropped) = filter_input(b"ok\x1b[12;4");
        assert_eq!(out, b"ok");
        assert_eq!(dropped, 6);
    }

    #[test]
    fn the_stream_keeps_what_a_tui_draws() {
        let tui: &[u8] = b"\x1b[?1049h\x1b[?2004h\x1b[?1006h\x1b[38;2;10;20;30mhello\x1b[0m \xe2\x9d\xaf\r\n\x1b[2K\x1b[3A\x1b[1;1H\x1b[?25l\x1b[?2026h\x1b[6 q\x1b7\x1b8\x1b(B";
        let mut s = StreamSanitizer::default();
        assert_eq!(s.feed(tui), tui);
    }

    #[test]
    fn the_stream_drops_every_hostile_or_querying_sequence() {
        let hostile: &[&[u8]] = &[
            b"\x1b]52;c;ZXZpbA==\x07",
            b"\x1b]0;title\x1b\\",
            b"\x1b]8;;http://evil.example\x07link\x1b]8;;\x07",
            b"\x1b]11;?\x07",
            b"\x1bP$qm\x1b\\",
            b"\x1b_Gf=100;AAAA\x1b\\",
            b"\x1b[c",
            b"\x1b[>c",
            b"\x1b[6n",
            b"\x1b[?6n",
            b"\x1b[?2026$p",
            b"\x1b[?u",
            b"\x1b[21t",
            b"\x1b[22;0t",
            b"\x1bZ",
            b"\x05",
            b"\x07",
            b"\x1b[?1;1000;9999h",
        ];
        for h in hostile {
            let mut s = StreamSanitizer::default();
            let out = s.feed(h);
            // Only the visible text of a hyperlink may survive.
            assert!(out == b"" || out == b"link", "{h:?} -> {out:?}");
        }
    }

    #[test]
    fn a_sequence_cut_between_chunks_is_judged_whole() {
        let mut s = StreamSanitizer::default();
        let mut out = s.feed(b"a\x1b[3");
        out.extend(s.feed(b"1mb\x1b]52;c;QQ"));
        out.extend(s.feed(b"==\x07c\x1b[6"));
        out.extend(s.feed(b"nd"));
        assert_eq!(out, b"a\x1b[31mbcd");
    }

    #[test]
    fn c1_controls_in_utf8_or_raw_form_are_dropped_and_other_text_survives() {
        let mut s = StreamSanitizer::default();
        let mut out = s.feed("a\u{9d}52;c;eA==\u{7}b\u{9b}6nc \u{e9}\u{a0}\u{276f}".as_bytes());
        out.extend(s.feed(&[0xc2]));
        out.extend(s.feed(&[0x9d, b'x']));
        assert_eq!(
            String::from_utf8(out).unwrap(),
            "a52;c;eA==b6nc \u{e9}\u{a0}\u{276f}x"
        );
    }

    #[test]
    fn the_modes_of_a_stream_are_set_again_the_alternate_screen_first() {
        let mut m = ModeState::default();
        m.feed(b"\x1b[?2004h\x1b[?1049h\x1b[?25l\x1b[2Jtext\x1b[?1000;1006h\x1b[?2026h\x1b[31mred\x1b[?2026l");
        assert_eq!(
            m.restore(),
            b"\x1b[?1049h\x1b[?2004h\x1b[?25l\x1b[?1000h\x1b[?1006h"
        );
        // The last word on a mode wins, and it keeps its place.
        m.feed(b"\x1b[?25h\x1b[?1049l");
        assert_eq!(
            m.restore(),
            b"\x1b[?1049l\x1b[?2004h\x1b[?25h\x1b[?1000h\x1b[?1006h"
        );
        // A sequence cut short changes nothing.
        let before = m.restore();
        m.feed(b"\x1b[?1004");
        assert_eq!(m.restore(), before);
        assert!(ModeState::default().restore().is_empty());
    }

    #[test]
    fn a_ring_that_rolled_replays_the_modes_of_what_it_lost() {
        // A full-screen CLI: its modes once at the start, then frames that only draw what changes.
        let mut clean = StreamSanitizer::default();
        let mut ring = ReplayRing::new(1024);
        ring.push(&clean.feed(
            b"\x1b[?1049h\x1b[?2004h\x1b[?1000h\x1b[?1006h\x1b[?25l\x1b[2J\x1b[Hfirst screen\r\n",
        ));
        let whole = ring.replay();
        assert!(whole.starts_with(b"\x1b[?1049h") && whole.ends_with(b"first screen\r\n"));
        for i in 0..200 {
            ring.push(
                &clean.feed(
                    format!(
                        "\x1b[{};1H\x1b[38;2;10;20;30mframe {i}\x1b[0m\r\n",
                        i % 20 + 1
                    )
                    .as_bytes(),
                ),
            );
        }
        let late = ring.replay();
        // The beginning is gone from the bytes kept, and the view is still put in the alternate screen, with the mouse, the
        // bracketed paste and the hidden cursor, before anything is drawn.
        assert!(late.len() < 2 * 1024 + 64, "{}", late.len());
        assert!(!late.windows(12).any(|w| w == b"first screen"));
        assert!(late.starts_with(b"\x1b[?1049h\x1b[?2004h\x1b[?1000h\x1b[?1006h\x1b[?25l"));
        // What follows starts at a boundary: a whole sequence or a new line, never the middle of one.
        let rest = &late[b"\x1b[?1049h\x1b[?2004h\x1b[?1000h\x1b[?1006h\x1b[?25l".len()..];
        assert!(matches!(rest[0], 0x1b | b'\n'), "{:?}", &rest[..8]);
        assert!(late.ends_with(b"frame 199\x1b[0m\r\n"));
        assert!(ReplayRing::new(8).replay().is_empty());
    }

    #[test]
    fn each_kind_of_input_is_told_from_the_others() {
        // The wheel, with or without a modifier, however many notches.
        assert_eq!(input_class(b"\x1b[<64;10;5M"), InputClass::Wheel);
        assert_eq!(
            input_class(b"\x1b[<65;10;5M\x1b[<69;10;5M\x1b[<80;1;1M"),
            InputClass::Wheel
        );
        // A button, its release, a drag, a motion: the pointer. One among wheel reports is enough.
        for report in [
            &b"\x1b[<0;10;5M"[..],
            b"\x1b[<0;10;5m",
            b"\x1b[<32;11;5M",
            b"\x1b[<35;11;5M",
            b"\x1b[<64;10;5M\x1b[<0;10;5M",
            b"\x1b[<64;10;5m",
            b"\x1b[<128;10;5M",
        ] {
            assert_eq!(input_class(report), InputClass::Pointer, "{report:?}");
        }
        // Anything else is keys: text, Enter, a paste, a report with a key after it, a report that is not one.
        for keys in [
            &b"1"[..],
            b"\r",
            b"\x1b[200~y\x1b[201~",
            b"\x1b[<0;10;5M\r",
            b"y\x1b[<64;10;5M",
            b"\x1b[<64;10M",
            b"\x1b[<64;10;5;7M",
            b"\x1b[<;10;5M",
            b"\x1b[<64;10;5",
            b"\x1b[A",
            b"",
        ] {
            assert_eq!(input_class(keys), InputClass::Keys, "{keys:?}");
        }
    }

    #[test]
    fn a_string_that_never_ends_stays_dropped_not_printed() {
        let mut s = StreamSanitizer::default();
        let out = s.feed(b"\x1b]52;c;AAAA");
        assert!(out.is_empty());
        assert!(s.feed(b"still inside").is_empty());
        assert_eq!(s.feed(b"\x07ok"), b"ok");
    }
}
