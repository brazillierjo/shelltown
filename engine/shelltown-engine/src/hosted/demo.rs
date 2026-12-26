//! The drawn screen of a simulated hosted session (demo mode): an original pictogram, the conversation as its CLI prints it, the
//! CLI's prompt and footer, and the echo of what is typed there. Nothing is launched. Like a real CLI, it is drawn for the columns
//! of its view and drawn again when the view's size changes (`demo_hosted_resize`): text wraps between words, rules span the width.
use super::{DemoLine, DEFAULT_COLS};
use crate::engine::Engine;
use shelltown_core::label::Locale;
use shelltown_core::neutralize::{mask_secrets, neutralize_text};
use shelltown_core::protocol::*;
use shelltown_core::termio::{filter_input, StreamSanitizer};

/// The narrowest screen drawn: a view narrower than this cuts the lines, as a terminal would.
const DEMO_MIN_COLUMNS: usize = 30;
/// Columns a row's mark takes (`❯ `, `⏺ `, or two spaces) before its text.
const MARK_COLUMNS: usize = 2;
/// Rows of conversation above the prompt.
const DEMO_ROWS: usize = 20;
/// Rows of a line said or pasted in the screen (a meeting relay, a send), and of the title above them: the rest is cut, with an
/// ellipsis.
const LINE_ROWS: usize = 4;
const TITLE_ROWS: usize = 2;
/// Characters kept of such a line: more than its rows hold in the widest view (400 columns).
const LINE_KEPT: usize = 2_048;

/// Columns a character takes in a terminal, never fewer than the page's terminal gives it (xterm.js and its Unicode 6 table),
/// so that a row drawn for the view never wraps there: none for a combining mark, a variation selector or a zero-width joiner
/// (each one in that table's zero-width list); two for the wide ones (Chinese, Japanese, Korean, full-width forms, CJK
/// extensions B and beyond) and for emoji, which terminals with a newer table draw wide (the page's draws them in one column:
/// a row then ends a column early, it is never cut). A sequence joined by zero-width joiners counts each of its emoji.
fn columns(c: char) -> usize {
    match c as u32 {
        // Combining marks (Latin, Cyrillic, Hebrew, Arabic, Thai, Hangul vowels and finals, symbols, half marks), zero-width
        // spaces and joiners, direction marks, variation selectors, the byte-order mark, tags.
        0x0300..=0x036F
        | 0x0483..=0x0486
        | 0x0488..=0x0489
        | 0x0591..=0x05BD
        | 0x05BF
        | 0x05C1..=0x05C2
        | 0x05C4..=0x05C5
        | 0x05C7
        | 0x0610..=0x0615
        | 0x064B..=0x065E
        | 0x0670
        | 0x06D6..=0x06E4
        | 0x06E7..=0x06E8
        | 0x06EA..=0x06ED
        | 0x0E31
        | 0x0E34..=0x0E3A
        | 0x0E47..=0x0E4E
        | 0x1160..=0x11FF
        | 0x1DC0..=0x1DCA
        | 0x1DFE..=0x1DFF
        | 0x200B..=0x200F
        | 0x202A..=0x202E
        | 0x2060..=0x2063
        | 0x206A..=0x206F
        | 0x20D0..=0x20EF
        | 0x302A..=0x302F
        | 0x3099..=0x309A
        | 0xFE00..=0xFE0F
        | 0xFE20..=0xFE23
        | 0xFEFF
        | 0xE0001
        | 0xE0020..=0xE007F
        | 0xE0100..=0xE01EF => 0,
        0x1100..=0x115F
        | 0x231A..=0x231B
        | 0x2329..=0x232A
        | 0x23E9..=0x23EC
        | 0x23F0
        | 0x23F3
        | 0x25FD..=0x25FE
        | 0x2614..=0x2615
        | 0x2648..=0x2653
        | 0x267F
        | 0x2693
        | 0x26A1
        | 0x26AA..=0x26AB
        | 0x26BD..=0x26BE
        | 0x26C4..=0x26C5
        | 0x26CE
        | 0x26D4
        | 0x26EA
        | 0x26F2..=0x26F3
        | 0x26F5
        | 0x26FA
        | 0x26FD
        | 0x2705
        | 0x270A..=0x270B
        | 0x2728
        | 0x274C
        | 0x274E
        | 0x2753..=0x2755
        | 0x2757
        | 0x2795..=0x2797
        | 0x27B0
        | 0x27BF
        | 0x2B1B..=0x2B1C
        | 0x2B50
        | 0x2B55
        | 0x2E80..=0x3029
        | 0x3030..=0x303E
        | 0x3040..=0x3098
        | 0x309B..=0xA4CF
        | 0xA960..=0xA97F
        | 0xAC00..=0xD7A3
        | 0xF900..=0xFAFF
        | 0xFE10..=0xFE19
        | 0xFE30..=0xFE6F
        | 0xFF00..=0xFF60
        | 0xFFE0..=0xFFE6
        | 0x16FE0..=0x18CFF
        | 0x1B000..=0x1B2FF
        | 0x1F004
        | 0x1F0CF
        | 0x1F18E
        | 0x1F191..=0x1F19A
        | 0x1F1E6..=0x1F1FF
        | 0x1F200..=0x1F2FF
        | 0x1F300..=0x1F64F
        | 0x1F680..=0x1F6FF
        | 0x1F7E0..=0x1F7EB
        | 0x1F90C..=0x1F9FF
        | 0x1FA70..=0x1FAFF
        | 0x20000..=0x2FFFD
        | 0x30000..=0x3FFFD => 2,
        _ => 1,
    }
}

fn width(text: &str) -> usize {
    text.chars().map(columns).sum()
}

/// A text cut into rows of `room` columns at most: at its line breaks, between words, and inside a word longer than a row (a
/// language written without spaces). Blank lines are dropped.
fn wrap(text: &str, room: usize) -> Vec<String> {
    let mut rows = Vec::new();
    for line in text.lines() {
        let (mut row, mut used) = (String::new(), 0);
        for word in line.split_whitespace() {
            if used > 0 && used + 1 + width(word) <= room {
                row.push(' ');
                used += 1;
            } else if used > 0 {
                rows.push(std::mem::take(&mut row));
                used = 0;
            }
            for c in word.chars() {
                if used + columns(c) > room {
                    rows.push(std::mem::take(&mut row));
                    used = 0;
                }
                row.push(c);
                used += columns(c);
            }
        }
        if !row.is_empty() {
            rows.push(row);
        }
    }
    rows
}

/// A text wrapped into `max` rows at most: when there is more, the last row kept ends with an ellipsis.
fn wrap_capped(text: &str, room: usize, max: usize) -> Vec<String> {
    let mut rows = wrap(text, room);
    if rows.len() > max {
        rows.truncate(max);
        if let Some(last) = rows.last_mut() {
            *last = clip(&format!("{last}\u{2026}"), room);
        }
    }
    rows
}

/// A line kept to `room` columns, ended by an ellipsis when it is longer.
fn clip(text: &str, room: usize) -> String {
    if width(text) <= room {
        return text.to_string();
    }
    if room == 0 {
        return String::new();
    }
    let (mut out, mut used) = (String::new(), 1);
    for c in text.chars() {
        if used + columns(c) > room {
            break;
        }
        out.push(c);
        used += columns(c);
    }
    out.push('\u{2026}');
    out
}

/// What a terminal shows of a Markdown answer's opening: its first paragraph that is not a heading, without the marks.
fn opening(markdown: &str) -> String {
    let paragraph = markdown
        .split("\n\n")
        .find(|p| !p.trim_start().starts_with('#'))
        .unwrap_or(markdown);
    paragraph
        .lines()
        .map(|l| l.trim_start_matches(['#', '>', ' ']).trim())
        .collect::<Vec<_>>()
        .join(" ")
        .replace(['*', '`'], "")
}

/// How a simulated CLI draws itself: Claude Code or Codex.
struct DemoCli {
    codex: bool,
    accent: &'static str,
    name: &'static str,
    prompt: &'static str,
    said: &'static str,
    /// Around what a tool was called with.
    call: (&'static str, &'static str),
    /// Before the one-line outcome of a call.
    outcome: &'static str,
}

impl DemoCli {
    fn of(codex: bool) -> DemoCli {
        if codex {
            DemoCli {
                codex,
                accent: "38;5;110",
                name: "Codex",
                prompt: "\u{203a}",
                said: "\u{2022}",
                call: (" ", ""),
                outcome: "\u{2514} ",
            }
        } else {
            DemoCli {
                codex,
                accent: "38;5;179",
                name: "Claude Code",
                prompt: "\u{276f}",
                said: "\u{23fa}",
                call: ("(", ")"),
                outcome: "\u{23bf}  ",
            }
        }
    }

    /// The mark before what the person asked or pasted.
    fn asked(&self) -> String {
        format!("\x1b[2m{}\x1b[0m", self.prompt)
    }

    /// The mark before what the agent said or did.
    fn answered(&self) -> String {
        format!("\x1b[{}m{}\x1b[0m", self.accent, self.said)
    }

    /// Rows behind a mark: the mark on the first, two spaces on the others, then a blank row.
    fn entry(mark: &str, rows: &[String]) -> Vec<String> {
        let mut out: Vec<String> = rows
            .iter()
            .enumerate()
            .map(|(i, r)| {
                if i == 0 {
                    format!("{mark} {r}")
                } else {
                    format!("  {r}")
                }
            })
            .collect();
        out.push(String::new());
        out
    }

    /// How the CLI names a tool on its screen; a tool of an MCP server by the server and its own name.
    fn tool(&self, t: &ToolBlock) -> String {
        if let Some(server) = &t.mcp_server {
            let name = t.name.rsplit("__").next().unwrap_or(&t.name);
            return format!("{server} - {name} (MCP)");
        }
        match (t.name.as_str(), self.codex) {
            ("Bash", true) => "Ran",
            ("Edit", false) => "Update",
            ("Edit", true) => "Edited",
            ("Write", true) => "Wrote",
            ("Grep", false) => "Search",
            ("Grep", true) => "Searched",
            (name, _) => name,
        }
        .to_string()
    }

    /// A message as the CLI prints it, in `room` columns after the marks: the person's words, the opening of each of the agent's
    /// answers, its tool calls with their one-line outcomes and the first lines an edit changed. Thinking, notices and images are
    /// left out, as a terminal folds them.
    fn message(&self, m: &Message, room: usize) -> Vec<String> {
        let mut rows = Vec::new();
        for block in &m.blocks {
            match block {
                Block::TextBlock(t) if m.role == MessageRole::Human => {
                    rows.extend(Self::entry(&self.asked(), &wrap(&t.text, room)));
                }
                Block::TextBlock(t) => {
                    rows.extend(Self::entry(
                        &self.answered(),
                        &wrap(&opening(&t.text), room),
                    ));
                }
                Block::ToolBlock(t) => {
                    let (name, (open, close)) = (self.tool(t), self.call);
                    let name = clip(&name, room);
                    let left = room.saturating_sub(width(&name) + width(open) + width(close));
                    let input = clip(t.input.summary.as_deref().unwrap_or_default(), left);
                    let mut call = vec![format!("\x1b[1m{name}\x1b[0m{open}{input}{close}")];
                    if let Some(outcome) = t.result.as_ref().and_then(|r| r.summary.as_deref()) {
                        call.push(format!(
                            "\x1b[2m{}{}\x1b[0m",
                            self.outcome,
                            clip(outcome, room.saturating_sub(width(self.outcome)))
                        ));
                    }
                    let changed = t.input.blocks.iter().flat_map(|b| match b {
                        ContentBlock::DiffBlock(d) => {
                            d.hunks.iter().flat_map(|h| &h.lines).collect()
                        }
                        _ => Vec::new(),
                    });
                    for line in changed.filter(|l| l.starts_with(['+', '-'])).take(4) {
                        let (colour, sign) = if line.starts_with('+') {
                            (32, '+')
                        } else {
                            (31, '-')
                        };
                        let text = clip(line[1..].trim_end(), room.saturating_sub(5));
                        call.push(format!("   \x1b[{colour}m{sign} {text}\x1b[0m"));
                    }
                    rows.extend(Self::entry(&self.answered(), &call));
                }
                _ => {}
            }
        }
        rows
    }
}

/// The opening of a simulated session's conversation as its CLI prints it in `room` columns after the marks: whole messages
/// from the first, as many as fit in the screen's rows. The same messages as the session's transcript.
fn demo_opening(
    cli: &DemoCli,
    sid: &str,
    seed: u64,
    locale: Locale,
    messages: u64,
    room: usize,
) -> Vec<String> {
    let mut rows = Vec::new();
    for ordinal in 0..messages {
        let next = cli.message(&crate::demo::demo_message(sid, seed, locale, ordinal), room);
        // Every entry ends with a blank row, the screen's last one included.
        if rows.len() + next.len() > DEMO_ROWS + 1 {
            break;
        }
        rows.extend(next);
    }
    rows
}

impl Engine {
    /// The columns a simulated screen is drawn for: its view's, as the last view to say its size said them.
    fn demo_columns(&self, sid: &str) -> usize {
        self.hosted
            .demo_cols
            .get(sid)
            .map_or(usize::from(DEFAULT_COLS), |&cols| usize::from(cols))
            .max(DEMO_MIN_COLUMNS)
    }

    /// A view of a simulated screen changed its size (`terminal.resize`, already within a terminal's bounds): as a real CLI
    /// does, the screen is drawn again for the views open on it when its columns changed.
    pub(super) fn demo_hosted_resize(&mut self, sid: &str, cols: u16) {
        if self.hosted.demo_cols.insert(sid.to_string(), cols) != Some(cols) {
            let screen = self.demo_screen(sid);
            self.terminal_send_output(sid, &screen);
        }
    }

    /// The drawn screen of a simulated hosted session, for its view's columns: an original pictogram and the CLI's name as text
    /// (no brand logo), then the opening of the session's conversation or, once something was said or pasted in it (meeting
    /// relays, sends), its title and those lines; and the CLI's own prompt and footer.
    pub(super) fn demo_screen(&self, sid: &str) -> Vec<u8> {
        let (locale, seed) = self
            .demo
            .as_ref()
            .map_or((Locale::En, 0), |d| (d.run.locale, d.run.seed));
        let entry = self.sessions.get(sid);
        let title = entry
            .and_then(|e| e.session.title.as_deref())
            .unwrap_or_default();
        let busy = entry
            .is_some_and(|e| e.session.terminal.screen == Some(Some(TerminalInfoScreen::Busy)));
        let codex = entry.is_some_and(|e| e.session.experimental);
        let cli = DemoCli::of(codex);
        let columns = self.demo_columns(sid);
        let room = columns - MARK_COLUMNS;
        let rule = "\u{2500}".repeat(columns);
        let (accent, name, prompt) = (cli.accent, cli.name, cli.prompt);
        let mut s = String::new();
        s.push_str("\x1b[?1049h\x1b[?2004h\x1b[2J\x1b[H");
        // A small terminal window drawn with box characters: Shelltown's own pictogram, the same for both CLIs.
        s.push_str(&format!(
            " \x1b[{accent}m\u{256d}\u{2500}\u{2500}\u{2500}\u{256e}\x1b[0m  \x1b[1m{name}\x1b[0m\r\n"
        ));
        s.push_str(&format!(
            " \x1b[{accent}m\u{2502}\u{203a}_ \u{2502}\x1b[0m  \x1b[2mShelltown demo\x1b[0m\r\n"
        ));
        s.push_str(&format!(
            " \x1b[{accent}m\u{2570}\u{2500}\u{2500}\u{2500}\u{256f}\x1b[0m\r\n\r\n"
        ));
        let lines = self.hosted.demo_lines.get(sid).filter(|l| !l.is_empty());
        let mut rows = match lines {
            None => demo_opening(
                &cli,
                sid,
                seed,
                locale,
                entry.map_or(0, |e| e.session.stats.messages),
                room,
            ),
            Some(_) => Vec::new(),
        };
        if rows.is_empty() {
            let mut title = wrap_capped(title, room, TITLE_ROWS);
            if title.is_empty() {
                title.push(String::new());
            }
            rows = DemoCli::entry(&cli.asked(), &title);
            // The latest lines that fit in the screen's rows, in their order: older ones went up, out of the screen.
            let mut said: Vec<Vec<String>> = Vec::new();
            let mut used = rows.len();
            for l in lines.into_iter().flatten().rev() {
                let mark = if l.pasted {
                    cli.asked()
                } else {
                    cli.answered()
                };
                let entry = DemoCli::entry(&mark, &wrap_capped(&l.text, room, LINE_ROWS));
                if used + entry.len() > DEMO_ROWS + 1 {
                    break;
                }
                used += entry.len();
                said.push(entry);
            }
            rows.extend(said.into_iter().rev().flatten());
        }
        for row in rows {
            s.push_str(&row);
            s.push_str("\r\n");
        }
        if busy {
            s.push_str(&format!(
                "\x1b[{accent}m\u{2736}\x1b[0m Working\u{2026}\r\n"
            ));
        }
        s.push_str(&format!(
            "\r\n\x1b[2m{rule}\x1b[0m\r\n{prompt} \r\n\x1b[2m{rule}\x1b[0m\r\n"
        ));
        // Claude Code's footer names its mode as the CLI does (2.1.292), the one the session started in.
        let mode = match entry.and_then(|e| e.session.permission_mode) {
            Some(PermissionMode::AcceptEdits) => "\u{23f5}\u{23f5} accept edits on",
            Some(PermissionMode::Plan) => "\u{23f8} plan mode on",
            Some(PermissionMode::Auto) => "\u{23f5}\u{23f5} auto mode on",
            Some(PermissionMode::BypassPermissions) => "\u{23f5}\u{23f5} bypass permissions on",
            _ => "\u{23f8} manual mode on",
        };
        let footer = match (codex, busy) {
            (true, true) => "esc to interrupt".to_string(),
            (true, false) => "\u{23ce} send".to_string(),
            (false, true) => format!("{mode} \u{b7} esc to interrupt"),
            (false, false) => format!("{mode} \u{b7} ? for shortcuts"),
        };
        s.push_str(&format!("  \x1b[2m{}\x1b[0m", clip(&footer, room)));
        s.into_bytes()
    }

    /// A line in a simulated hosted screen (`pasted`: what Shelltown pasted, as the person's message; otherwise the CLI's
    /// answer), then the screen is drawn again for the views that show it. The last six lines are kept, cleaned; they are
    /// wrapped when drawn, for the view's columns.
    pub(crate) fn demo_screen_line(&mut self, sid: &str, text: &str, pasted: bool) {
        if !self.demo_hosted(sid) {
            return;
        }
        let text = mask_secrets(&neutralize_text(text))
            .text
            .chars()
            .take(LINE_KEPT)
            .collect();
        let lines = self.hosted.demo_lines.entry(sid.to_string()).or_default();
        lines.push(DemoLine { text, pasted });
        let extra = lines.len().saturating_sub(6);
        lines.drain(..extra);
        // Drawn again only for the views that show it.
        if self.terminal.subs.values().any(|s| s.session == sid) {
            let screen = self.demo_screen(sid);
            self.terminal_send_output(sid, &screen);
        }
    }

    /// The demo meeting: a relay is pasted into the next participant's drawn screen.
    pub(crate) fn demo_meeting_relay(&mut self, step: &crate::meeting::Step) {
        if let crate::meeting::Step::Send { session, text } = step {
            self.demo_screen_line(session, text, true);
        }
    }

    /// The simulated CLI shows the images where its cursor is, as Claude Code does in its input box.
    pub(super) fn demo_hosted_attach(&mut self, sub: &str, n: usize) -> TerminalAttachResult {
        use std::fmt::Write as _;
        let markers = (1..=n).fold(String::new(), |mut out, i| {
            let _ = write!(out, "[Image #{i}] ");
            out
        });
        self.send_screen_frame(sub, markers.as_bytes());
        TerminalAttachResult { pasted: n as u64 }
    }

    /// What typing does in a simulated hosted screen: the keys are filtered like the real ones, printable text is echoed.
    pub(super) fn demo_hosted_input(&mut self, sub: &str, data: &str) -> TerminalInputResult {
        let (bytes, dropped) = filter_input(data.as_bytes());
        let mut echo = Vec::new();
        for &b in &bytes {
            match b {
                b'\r' | b'\n' => echo.extend_from_slice(b"\r\n"),
                0x7f => echo.extend_from_slice(b"\x08 \x08"),
                0x20..=0x7e | 0x80..=0xff | b'\t' => echo.push(b),
                _ => {}
            }
        }
        // Only text and the line ends come back: a key's escape sequence moves nothing in a simulation.
        let echo = StreamSanitizer::default().feed(&echo);
        if !echo.is_empty() {
            self.send_screen_frame(sub, &echo);
        }
        TerminalInputResult {
            accepted: bytes.len() as u64,
            dropped: dropped as u64,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A drawn row as the terminal shows it: without its colour sequences.
    fn plain(row: &str) -> String {
        let (mut out, mut sequence) = (String::new(), false);
        for c in row.chars() {
            match c {
                '\x1b' => sequence = true,
                _ if sequence => sequence = !c.is_ascii_alphabetic(),
                _ => out.push(c),
            }
        }
        out
    }

    /// The widths the tests draw for: a wide view, the conversation panel's default (about 66 columns), a 420 px panel (about
    /// 40), and the narrowest screen drawn.
    const WIDTHS: [usize; 4] = [120, 66, 40, DEMO_MIN_COLUMNS];

    /// A simulated screen opens on its session's conversation, the transcript's first messages, in every language and for both
    /// CLIs, within its rows and the view's columns.
    #[test]
    fn a_simulated_screen_opens_on_its_conversation_within_its_rows_and_columns() {
        for locale in Locale::ALL {
            for n in 0..40u64 {
                let sid = format!("ses_demo{n:04}");
                let first = crate::demo::demo_message(&sid, 7, locale, 0);
                let Some(Block::TextBlock(asked)) = first.blocks.first() else {
                    panic!("{sid}: a conversation opens with the person's words")
                };
                for (codex, columns) in [false, true]
                    .into_iter()
                    .flat_map(|c| WIDTHS.map(|w| (c, w)))
                {
                    let cli = DemoCli::of(codex);
                    let room = columns - MARK_COLUMNS;
                    let rows: Vec<String> = demo_opening(&cli, &sid, 7, locale, 30, room)
                        .iter()
                        .map(|r| plain(r))
                        .collect();
                    assert!(rows.len() <= DEMO_ROWS + 1, "{sid}: {} rows", rows.len());
                    assert_eq!(
                        rows[0],
                        format!("{} {}", cli.prompt, wrap(&asked.text, room)[0]),
                        "{sid}"
                    );
                    assert!(
                        rows.iter().any(|r| r.starts_with(cli.said)),
                        "{sid} at {columns}: the agent answers: {rows:?}"
                    );
                    assert_eq!(rows.last().map(String::as_str), Some(""), "{sid}");
                    for row in &rows {
                        assert!(
                            width(row) <= columns,
                            "{sid}: {row:?} is wider than {columns}"
                        );
                        assert!(!row.contains("demo."), "{sid}: a code leaks in {row:?}");
                    }
                }
            }
        }
        // Each CLI names a call its own way; a tool of an MCP server by the server and its own name.
        let any = (0..40)
            .flat_map(|o| crate::demo::demo_message("ses_demo0000", 7, Locale::En, o).blocks)
            .find_map(|b| match b {
                Block::ToolBlock(t) => Some(t),
                _ => None,
            })
            .expect("a demo conversation calls a tool");
        let tool = |name: &str, server: Option<&str>| ToolBlock {
            name: name.into(),
            mcp_server: server.map(str::to_string),
            ..any.clone()
        };
        assert_eq!(DemoCli::of(false).tool(&tool("Edit", None)), "Update");
        assert_eq!(DemoCli::of(true).tool(&tool("Bash", None)), "Ran");
        assert_eq!(
            DemoCli::of(false).tool(&tool("mcp__docs__search_docs", Some("docs"))),
            "docs - search_docs (MCP)"
        );
    }

    /// `rows` hold the words of `text` in order: every word that fits in `room` columns whole on one row, a longer one (a language
    /// written without spaces) cut only where a row is full.
    fn assert_cut_between_words(text: &str, rows: &[String], room: usize) {
        for row in rows {
            assert!(width(row) <= room, "{row:?} is wider than {room}");
        }
        let mut pieces = rows.iter().flat_map(|r| r.split_whitespace());
        for word in text.split_whitespace() {
            if width(word) <= room {
                assert_eq!(
                    pieces.next(),
                    Some(word),
                    "{word:?} cut at {room}: {rows:?}"
                );
                continue;
            }
            let mut joined = String::new();
            while joined.len() < word.len() {
                let piece = pieces.next().expect("the rest of a long word");
                assert!(joined.is_empty() || width(piece) <= room);
                joined.push_str(piece);
            }
            assert_eq!(joined, word, "at {room}: {rows:?}");
        }
        assert_eq!(pieces.next(), None, "nothing added at {room}: {rows:?}");
    }

    /// The panel's default width (about 66 columns) and a 420 px panel (about 40): every text of the demo's conversations, in
    /// every language, wraps between words.
    #[test]
    fn the_demo_wraps_between_words_at_the_panels_widths() {
        for columns in [66, 40] {
            let room = columns - MARK_COLUMNS;
            for locale in Locale::ALL {
                for n in 0..40u64 {
                    let sid = format!("ses_demo{n:04}");
                    for ordinal in 0..12 {
                        for block in crate::demo::demo_message(&sid, 7, locale, ordinal).blocks {
                            if let Block::TextBlock(t) = block {
                                for text in [t.text.clone(), opening(&t.text)] {
                                    assert_cut_between_words(&text, &wrap(&text, room), room);
                                }
                            }
                        }
                    }
                }
            }
        }
        // What a narrow view leaves of a long word: whole rows of it.
        assert_cut_between_words(
            "a supercalifragilistic b",
            &wrap("a supercalifragilistic b", 8),
            8,
        );
    }

    #[test]
    fn a_simulated_screen_counts_columns_not_characters() {
        assert_eq!(wrap("un deux trois", 8), ["un deux", "trois"]);
        assert_eq!(
            wrap("\u{65e5}\u{672c}\u{8a9e}\u{3067}\u{3059}", 6),
            ["\u{65e5}\u{672c}\u{8a9e}", "\u{3067}\u{3059}"]
        );
        assert_eq!(wrap("a\n\nb", 8), ["a", "b"]);
        assert_eq!(clip("abcd", 4), "abcd");
        assert_eq!(clip("abcdef", 4), "abc\u{2026}");
        assert_eq!(
            clip("\u{65e5}\u{672c}\u{8a9e}", 5),
            "\u{65e5}\u{672c}\u{2026}"
        );
        assert_eq!(
            opening("## Overview\n\nThe **engine** and `ui`.\n\n- a"),
            "The engine and ui."
        );
        assert_eq!(opening("# Only a heading"), "Only a heading");
        assert_eq!(clip("abc", 0), "");
    }

    /// Emoji and CJK extension B take two columns, a combining accent, a variation selector and a zero-width joiner none.
    const MIXED: [&str; 4] = [
        "\u{1F600}",                                   // an emoji
        "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}", // a family: three emoji joined by zero-width joiners
        "\u{20BB7}\u{91CE}\u{5BB6}",                   // CJK extension B, then two ideographs
        "cafe\u{301}",                                 // a decomposed accent
    ];

    #[test]
    fn columns_are_counted_as_a_terminal_draws_them() {
        assert_eq!(width(MIXED[0]), 2);
        assert_eq!(
            width(MIXED[1]),
            6,
            "each emoji of the sequence, joiners none"
        );
        assert_eq!(width(MIXED[2]), 6);
        assert_eq!(width(MIXED[3]), 4);
        assert_eq!(
            width("\u{2764}\u{FE0F}"),
            1,
            "a variation selector takes none"
        );
        assert_eq!(width("\u{1F1EB}\u{1F1F7}"), 4, "a flag: two indicators");
        assert_eq!(
            width("\u{30A2}\u{3099}"),
            2,
            "a kana and its combining sound mark"
        );
        assert_eq!(
            width("\u{2500}\u{2736}\u{276F}\u{23FA}"),
            4,
            "the screen's own marks"
        );
        assert_eq!(
            clip("\u{1F600}\u{1F600}\u{1F600}", 5),
            "\u{1F600}\u{1F600}\u{2026}"
        );
        assert_eq!(clip("e\u{301}e\u{301}e\u{301}", 2), "e\u{301}\u{2026}");
    }

    /// A send or a relay with emoji, a joined sequence, CJK extension B and decomposed accents, at the panel's default width
    /// (about 66 columns) and a 420 px panel (about 40): no row wider than the view, no word cut that fits, and no accent or
    /// joiner thrown to the start of a row.
    #[test]
    fn mixed_text_wraps_within_the_view_at_the_panels_widths() {
        let text = (0..14)
            .map(|i| format!("{} mot{i}", MIXED[i % MIXED.len()]))
            .collect::<Vec<_>>()
            .join(" ");
        for view in [66, 40] {
            let room = view - MARK_COLUMNS;
            let rows = wrap(&text, room);
            assert!(rows.len() > 1, "{rows:?}");
            assert_cut_between_words(&text, &rows, room);
            for row in &rows {
                assert!(
                    row.chars().next().is_some_and(|c| columns(c) > 0),
                    "{row:?} starts with a zero-width character"
                );
            }
            // A word wider than the row (an unbroken run of emoji) is cut between whole characters, a joiner kept with what
            // it joins.
            let run = MIXED[1].repeat(10);
            let cut = wrap(&run, room);
            assert!(cut.iter().all(|r| width(r) <= room), "{cut:?}");
            assert_eq!(cut.concat(), run);
        }
    }

    /// The title above a screen's lines takes two rows at most, cut with an ellipsis; the lines below it, four each.
    #[test]
    fn a_long_title_or_line_is_cut_with_an_ellipsis() {
        let long =
            "Refactor the session store so that every reader goes through one connection pool"
                .repeat(3);
        for room in [64, 38] {
            let rows = wrap_capped(&long, room, TITLE_ROWS);
            assert_eq!(rows.len(), TITLE_ROWS, "{rows:?}");
            assert!(rows.iter().all(|r| width(r) <= room), "{rows:?}");
            assert!(rows[1].ends_with('\u{2026}'), "{rows:?}");
            assert_eq!(wrap_capped(&long, room, LINE_ROWS).len(), LINE_ROWS);
        }
        // What fits is left whole.
        assert_eq!(wrap_capped("short title", 38, TITLE_ROWS), ["short title"]);
    }

    /// The whole screen of every simulated hosted session, drawn for its view: no line wider than the view at the panel's widths
    /// and at the narrowest, and drawn again when the view's columns change.
    #[cfg(feature = "test-tools")]
    #[test]
    fn a_simulated_screen_is_drawn_for_its_views_columns() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let _entered = runtime.enter();
        let options = crate::args::Options::parse(
            ["--client-fd", "3", "--count-only", "--no-local"]
                .into_iter()
                .map(str::to_string),
        )
        .unwrap();
        let mut e = Engine::new(options).unwrap();
        e.start_demo("all-states", 7, 1.0, Locale::Fr).unwrap();
        let hosted: Vec<String> = e
            .sessions
            .keys()
            .filter(|sid| e.demo_hosted(sid))
            .cloned()
            .collect();
        assert!(hosted.len() >= 2, "{hosted:?}");
        // A meeting relay in one of them: a long line, wrapped when drawn.
        e.demo_screen_line(
            &hosted[0],
            &"a relayed answer with many words ".repeat(12),
            true,
        );
        let lines = |e: &Engine, sid: &str| -> Vec<String> {
            String::from_utf8(e.demo_screen(sid))
                .unwrap()
                .split("\r\n")
                .map(plain)
                .collect()
        };
        for columns in [66u16, 40, 20] {
            for sid in &hosted {
                e.demo_hosted_resize(sid, columns);
                let drawn = lines(&e, sid);
                let wide = usize::from(columns).max(DEMO_MIN_COLUMNS);
                assert!(drawn.len() > 8, "{sid}: {drawn:?}");
                for line in &drawn {
                    assert!(width(line) <= wide, "{sid} at {columns}: {line:?}");
                }
                // The rules span the view, as the CLI's own.
                assert!(drawn.iter().any(|l| *l == "\u{2500}".repeat(wide)), "{sid}");
            }
        }
        assert!(lines(&e, &hosted[0])
            .iter()
            .any(|l| l.contains("relayed answer")));

        // A long title and six long sends with emoji and CJK extension B: the title takes two rows, cut with an ellipsis, the
        // latest lines that fit are shown, and the conversation keeps within the screen's rows, at both panel widths.
        let sid = hosted[1].clone();
        if let Some(entry) = e.sessions.get_mut(&sid) {
            entry.session.title =
                Some("A title far too long for two rows of a narrow panel ".repeat(4));
        }
        for i in 0..6 {
            e.demo_screen_line(
                &sid,
                &format!("send {i}: {} ", MIXED.join(" ")).repeat(6),
                i % 2 == 0,
            );
        }
        for columns in [66u16, 40] {
            e.demo_hosted_resize(&sid, columns);
            let drawn = lines(&e, &sid);
            let wide = usize::from(columns);
            assert!(drawn.iter().all(|l| width(l) <= wide), "{drawn:?}");
            // The conversation: from the row after the pictogram's blank row to the blank row before the first rule.
            let rule = "\u{2500}".repeat(wide);
            let end = drawn.iter().position(|l| *l == rule).unwrap();
            let conversation = &drawn[4..end - 1];
            assert!(conversation.len() <= DEMO_ROWS + 2, "{conversation:#?}");
            assert!(
                conversation[0].starts_with(['\u{276F}', '\u{203A}']),
                "the title, after the prompt's mark: {conversation:#?}"
            );
            assert!(conversation[1].ends_with('\u{2026}'), "{conversation:#?}");
            assert!(
                conversation[2].is_empty(),
                "two rows of title: {conversation:#?}"
            );
            assert!(
                conversation.iter().any(|l| l.contains("send 5:")),
                "the latest line is shown: {conversation:#?}"
            );
            assert!(!conversation.iter().any(|l| l.contains("send 0:")));
        }
    }
}
