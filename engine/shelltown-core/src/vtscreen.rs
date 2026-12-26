//! A small terminal screen model for the interactive CLIs Shelltown hosts (decision 0030).
//!
//! It is not a full emulator: it keeps the character grid, the cursor, the scroll region, the alternate screen, and the two
//! modes Shelltown needs (`?2004` bracketed paste). It answers the terminal queries a CLI sends at start-up (cursor position,
//! device attributes, colours) so that the CLI does not wait for a client; those answers are the engine's own and are the
//! only replies that ever reach the process (the page's replies are dropped, see `termio`).
//!
//! `classify` reads the visible rows and says whether the CLI is at an empty prompt, being typed into, working, or showing
//! a dialog. It errs on the side of "not idle": the caller writes text only on a positive `Prompt::Idle`.

/// The CLI whose screen is read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cli {
    Claude,
    Codex,
}

/// What the screen shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Prompt {
    /// An empty input box, nothing running, no dialog.
    Idle,
    /// The input box holds text (the person is typing in the terminal).
    Typing,
    /// A turn is running (`esc to interrupt`).
    Busy,
    /// A question or a permission dialog is open.
    Dialog,
    /// Nothing recognised: start-up, a full-screen view, an unknown layout.
    Unknown,
}

const MAX_PARAMS: usize = 64;
const MAX_STRING: usize = 256;
const MAX_REPLIES: usize = 4096;

#[derive(Clone, Copy, PartialEq, Eq)]
enum St {
    Ground,
    Esc,
    /// After `ESC` and one intermediate byte (`ESC ( B` and friends).
    EscInter,
    Csi,
    /// OSC, DCS, APC, PM, SOS: a string ended by BEL or ST. `Str(b'P')` keeps the first bytes for `DECRQSS`.
    Str(u8),
    StrEsc(u8),
}

#[derive(Clone)]
struct Grid {
    cells: Vec<Vec<char>>,
}

impl Grid {
    fn new(rows: usize, cols: usize) -> Grid {
        Grid {
            cells: vec![vec![' '; cols]; rows],
        }
    }
}

/// The screen.
pub struct Screen {
    rows: usize,
    cols: usize,
    grid: Grid,
    /// The main screen while the alternate one is shown.
    main: Option<(Grid, usize, usize)>,
    cx: usize,
    cy: usize,
    saved: (usize, usize),
    top: usize,
    bottom: usize,
    wrap_pending: bool,
    bracketed: bool,
    state: St,
    params: Vec<u8>,
    string: Vec<u8>,
    utf8: Vec<u8>,
    replies: Vec<u8>,
}

impl Screen {
    pub fn new(rows: usize, cols: usize) -> Screen {
        let (rows, cols) = (rows.clamp(2, 400), cols.clamp(2, 1000));
        Screen {
            rows,
            cols,
            grid: Grid::new(rows, cols),
            main: None,
            cx: 0,
            cy: 0,
            saved: (0, 0),
            top: 0,
            bottom: rows - 1,
            wrap_pending: false,
            bracketed: false,
            state: St::Ground,
            params: Vec::new(),
            string: Vec::new(),
            utf8: Vec::new(),
            replies: Vec::new(),
        }
    }

    pub fn size(&self) -> (usize, usize) {
        (self.rows, self.cols)
    }

    /// The CLI asked for bracketed paste (`CSI ? 2004 h`): text can be pasted as one block.
    pub fn bracketed_paste(&self) -> bool {
        self.bracketed
    }

    /// Bytes the terminal answers to the queries it saw since the last call, to write to the process.
    pub fn take_replies(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.replies)
    }

    pub fn resize(&mut self, rows: usize, cols: usize) {
        let (rows, cols) = (rows.clamp(2, 400), cols.clamp(2, 1000));
        let fit = |g: &mut Grid| {
            g.cells.resize(rows, vec![' '; cols]);
            for r in &mut g.cells {
                r.resize(cols, ' ');
            }
        };
        fit(&mut self.grid);
        if let Some((g, _, _)) = &mut self.main {
            fit(g);
        }
        self.rows = rows;
        self.cols = cols;
        self.top = 0;
        self.bottom = rows - 1;
        self.cy = self.cy.min(rows - 1);
        self.cx = self.cx.min(cols - 1);
        self.wrap_pending = false;
    }

    /// The visible rows, trailing blanks removed.
    pub fn lines(&self) -> Vec<String> {
        self.grid
            .cells
            .iter()
            .map(|r| r.iter().collect::<String>().trim_end().to_string())
            .collect()
    }

    /// The visible text, blank rows at the bottom removed.
    pub fn text(&self) -> String {
        let mut l = self.lines();
        while l.last().is_some_and(String::is_empty) {
            l.pop();
        }
        l.join("\n")
    }

    pub fn feed(&mut self, data: &[u8]) {
        for &b in data {
            self.step(b);
        }
    }

    fn step(&mut self, b: u8) {
        match self.state {
            St::Ground => self.ground(b),
            St::Esc => self.escape(b),
            St::EscInter => self.state = St::Ground,
            St::Csi => self.csi_byte(b),
            St::Str(kind) => match b {
                0x07 => self.end_string(kind),
                0x1b => self.state = St::StrEsc(kind),
                // A string that never ends must not swallow the screen for good: CAN, SUB and a bare newline abort it.
                0x18 | 0x1a => {
                    self.string.clear();
                    self.state = St::Ground;
                }
                _ => {
                    if self.string.len() < MAX_STRING {
                        self.string.push(b);
                    }
                }
            },
            St::StrEsc(kind) => {
                if b == b'\\' {
                    self.end_string(kind);
                } else {
                    self.string.clear();
                    self.state = St::Ground;
                    self.escape(b);
                }
            }
        }
    }

    fn ground(&mut self, b: u8) {
        if !self.utf8.is_empty() || b >= 0x80 {
            self.utf8.push(b);
            match std::str::from_utf8(&self.utf8) {
                Ok(s) => {
                    let ch = s.chars().next().unwrap_or(' ');
                    self.utf8.clear();
                    self.put(ch);
                }
                Err(e) if e.error_len().is_none() && self.utf8.len() < 4 => {}
                Err(_) => {
                    self.utf8.clear();
                    self.put('\u{fffd}');
                }
            }
            return;
        }
        match b {
            0x1b => self.state = St::Esc,
            b'\n' | 0x0b | 0x0c => self.line_feed(),
            b'\r' => {
                self.cx = 0;
                self.wrap_pending = false;
            }
            0x08 => {
                self.cx = self.cx.saturating_sub(1);
                self.wrap_pending = false;
            }
            b'\t' => {
                self.cx = ((self.cx / 8 + 1) * 8).min(self.cols - 1);
                self.wrap_pending = false;
            }
            0x20..=0x7e => self.put(b as char),
            _ => {}
        }
    }

    fn put(&mut self, ch: char) {
        if self.wrap_pending {
            self.cx = 0;
            self.line_feed();
        }
        self.grid.cells[self.cy][self.cx] = ch;
        if self.cx + 1 >= self.cols {
            self.wrap_pending = true;
        } else {
            self.cx += 1;
        }
    }

    fn line_feed(&mut self) {
        self.wrap_pending = false;
        if self.cy == self.bottom {
            self.scroll_up(1);
        } else if self.cy + 1 < self.rows {
            self.cy += 1;
        }
    }

    fn scroll_up(&mut self, n: usize) {
        for _ in 0..n.min(self.bottom - self.top + 1) {
            self.grid.cells.remove(self.top);
            self.grid.cells.insert(self.bottom, vec![' '; self.cols]);
        }
    }

    fn scroll_down(&mut self, n: usize) {
        for _ in 0..n.min(self.bottom - self.top + 1) {
            self.grid.cells.remove(self.bottom);
            self.grid.cells.insert(self.top, vec![' '; self.cols]);
        }
    }

    fn escape(&mut self, b: u8) {
        self.state = St::Ground;
        match b {
            b'[' => {
                self.params.clear();
                self.state = St::Csi;
            }
            b']' | b'P' | b'_' | b'^' | b'X' => {
                self.string.clear();
                self.state = St::Str(b);
            }
            b'(' | b')' | b'*' | b'+' | b'#' | b' ' => self.state = St::EscInter,
            b'7' => self.saved = (self.cx, self.cy),
            b'8' => {
                self.cx = self.saved.0.min(self.cols - 1);
                self.cy = self.saved.1.min(self.rows - 1);
                self.wrap_pending = false;
            }
            b'M' => {
                if self.cy == self.top {
                    self.scroll_down(1);
                } else {
                    self.cy = self.cy.saturating_sub(1);
                }
            }
            b'D' => self.line_feed(),
            b'E' => {
                self.cx = 0;
                self.line_feed();
            }
            b'c' => {
                let (r, c) = (self.rows, self.cols);
                let replies = std::mem::take(&mut self.replies);
                *self = Screen::new(r, c);
                self.replies = replies;
            }
            _ => {}
        }
    }

    fn csi_byte(&mut self, b: u8) {
        match b {
            0x20..=0x3f => {
                if self.params.len() < MAX_PARAMS {
                    self.params.push(b);
                }
            }
            0x40..=0x7e => {
                let params = std::mem::take(&mut self.params);
                self.state = St::Ground;
                self.csi(&params, b);
            }
            0x1b => {
                self.params.clear();
                self.state = St::Esc;
            }
            0x18 | 0x1a => self.state = St::Ground,
            _ => {}
        }
    }

    fn end_string(&mut self, kind: u8) {
        let s = std::mem::take(&mut self.string);
        self.state = St::Ground;
        match kind {
            // Colour queries: the foreground and the background of a dark terminal.
            b']' => {
                if s == b"10;?" {
                    self.reply(b"\x1b]10;rgb:e5e5/e5e5/e5e5\x1b\\");
                } else if s == b"11;?" {
                    self.reply(b"\x1b]11;rgb:1010/1010/1010\x1b\\");
                }
            }
            // DECRQSS: "not recognised".
            b'P' if s.starts_with(b"$q") => self.reply(b"\x1bP0$r\x1b\\"),
            _ => {}
        }
    }

    fn reply(&mut self, bytes: &[u8]) {
        if self.replies.len() + bytes.len() <= MAX_REPLIES {
            self.replies.extend_from_slice(bytes);
        }
    }

    fn csi(&mut self, raw: &[u8], fin: u8) {
        let private = raw
            .first()
            .is_some_and(|b| matches!(b, b'?' | b'>' | b'<' | b'='));
        let inter = raw.iter().any(|b| (0x20..=0x2f).contains(b));
        let text: String = raw
            .iter()
            .filter(|b| b.is_ascii_digit() || **b == b';')
            .map(|b| *b as char)
            .collect();
        let nums: Vec<usize> = text
            .split(';')
            .map(|p| p.parse::<usize>().unwrap_or(0))
            .collect();
        let arg = |i: usize, default: usize| match nums.get(i) {
            Some(&n) if n > 0 => n,
            _ => default,
        };
        if private || inter {
            self.csi_private(raw, &nums, fin, private);
            return;
        }
        self.wrap_pending = false;
        match fin {
            b'A' => self.cy = self.cy.saturating_sub(arg(0, 1)),
            b'B' | b'e' => self.cy = (self.cy + arg(0, 1)).min(self.rows - 1),
            b'C' | b'a' => self.cx = (self.cx + arg(0, 1)).min(self.cols - 1),
            b'D' => self.cx = self.cx.saturating_sub(arg(0, 1)),
            b'E' => {
                self.cy = (self.cy + arg(0, 1)).min(self.rows - 1);
                self.cx = 0;
            }
            b'F' => {
                self.cy = self.cy.saturating_sub(arg(0, 1));
                self.cx = 0;
            }
            b'G' | b'`' => self.cx = (arg(0, 1) - 1).min(self.cols - 1),
            b'H' | b'f' => {
                self.cy = (arg(0, 1) - 1).min(self.rows - 1);
                self.cx = (arg(1, 1) - 1).min(self.cols - 1);
            }
            b'd' => self.cy = (arg(0, 1) - 1).min(self.rows - 1),
            b'J' => match nums.first().copied().unwrap_or(0) {
                0 => {
                    self.erase_line_from(self.cy, self.cx);
                    for r in self.cy + 1..self.rows {
                        self.grid.cells[r].fill(' ');
                    }
                }
                1 => {
                    for r in 0..self.cy {
                        self.grid.cells[r].fill(' ');
                    }
                    let end = (self.cx + 1).min(self.cols);
                    self.grid.cells[self.cy][..end].fill(' ');
                }
                2 | 3 => {
                    for r in &mut self.grid.cells {
                        r.fill(' ');
                    }
                }
                _ => {}
            },
            b'K' => match nums.first().copied().unwrap_or(0) {
                0 => self.erase_line_from(self.cy, self.cx),
                1 => {
                    let end = (self.cx + 1).min(self.cols);
                    self.grid.cells[self.cy][..end].fill(' ');
                }
                2 => self.grid.cells[self.cy].fill(' '),
                _ => {}
            },
            b'L' => {
                if (self.top..=self.bottom).contains(&self.cy) {
                    for _ in 0..arg(0, 1).min(self.bottom - self.cy + 1) {
                        self.grid.cells.remove(self.bottom);
                        self.grid.cells.insert(self.cy, vec![' '; self.cols]);
                    }
                }
            }
            b'M' => {
                if (self.top..=self.bottom).contains(&self.cy) {
                    for _ in 0..arg(0, 1).min(self.bottom - self.cy + 1) {
                        self.grid.cells.remove(self.cy);
                        self.grid.cells.insert(self.bottom, vec![' '; self.cols]);
                    }
                }
            }
            b'P' => {
                let n = arg(0, 1).min(self.cols - self.cx);
                let row = &mut self.grid.cells[self.cy];
                row.drain(self.cx..self.cx + n);
                row.extend(std::iter::repeat_n(' ', n));
            }
            b'@' => {
                let n = arg(0, 1).min(self.cols - self.cx);
                let row = &mut self.grid.cells[self.cy];
                for _ in 0..n {
                    row.pop();
                    row.insert(self.cx, ' ');
                }
            }
            b'X' => {
                let end = (self.cx + arg(0, 1)).min(self.cols);
                self.grid.cells[self.cy][self.cx..end].fill(' ');
            }
            b'S' => self.scroll_up(arg(0, 1)),
            b'T' => self.scroll_down(arg(0, 1)),
            b'r' => {
                let top = arg(0, 1) - 1;
                let bottom = arg(1, self.rows) - 1;
                if top < bottom && bottom < self.rows {
                    self.top = top;
                    self.bottom = bottom;
                } else {
                    self.top = 0;
                    self.bottom = self.rows - 1;
                }
                self.cx = 0;
                self.cy = 0;
            }
            b's' => self.saved = (self.cx, self.cy),
            b'u' => {
                self.cx = self.saved.0.min(self.cols - 1);
                self.cy = self.saved.1.min(self.rows - 1);
            }
            b'n' => match nums.first().copied().unwrap_or(0) {
                5 => self.reply(b"\x1b[0n"),
                6 => {
                    let r = format!("\x1b[{};{}R", self.cy + 1, self.cx + 1);
                    self.reply(r.as_bytes());
                }
                _ => {}
            },
            b'c' => self.reply(b"\x1b[?62;c"),
            _ => {}
        }
    }

    fn erase_line_from(&mut self, row: usize, col: usize) {
        if col < self.cols {
            self.grid.cells[row][col..].fill(' ');
        }
    }

    fn csi_private(&mut self, raw: &[u8], nums: &[usize], fin: u8, private: bool) {
        let lead = raw.first().copied().unwrap_or(0);
        match (lead, fin) {
            (b'?', b'h' | b'l') => {
                let on = fin == b'h';
                for &mode in nums {
                    match mode {
                        2004 => self.bracketed = on,
                        47 | 1047 | 1049 => self.alt_screen(on),
                        _ => {}
                    }
                }
            }
            // DA2: a plain xterm-like answer.
            (b'>', b'c') => self.reply(b"\x1b[>0;0;0c"),
            // DECRQM (`CSI ? Pm $ p`): every mode is "not recognised".
            (b'?', b'p') if raw.contains(&b'$') => {
                let r = format!("\x1b[?{};0$y", nums.first().copied().unwrap_or(0));
                self.reply(r.as_bytes());
            }
            _ => {
                let _ = private;
            }
        }
    }

    fn alt_screen(&mut self, on: bool) {
        if on && self.main.is_none() {
            let fresh = Grid::new(self.rows, self.cols);
            let main = std::mem::replace(&mut self.grid, fresh);
            self.main = Some((main, self.cx, self.cy));
            self.cx = 0;
            self.cy = 0;
            self.wrap_pending = false;
        } else if !on {
            if let Some((g, x, y)) = self.main.take() {
                self.grid = g;
                self.cx = x.min(self.cols - 1);
                self.cy = y.min(self.rows - 1);
                self.wrap_pending = false;
            }
        }
    }

    /// The permission mode Claude Code's footer says, under its input box ("⏸ manual mode on", "⏵⏵ accept edits on"…), as the
    /// protocol names it: the mode the person just switched to (Shift+Tab, issue 122), before the transcript records it. Only the
    /// rows under the last input box count: what an answer prints is above it. None when the footer names no mode.
    pub fn claude_mode(&self) -> Option<&'static str> {
        const MODES: &[(&str, &str)] = &[
            ("manual mode on", "manual"),
            ("accept edits on", "acceptEdits"),
            ("plan mode on", "plan"),
            ("auto mode on", "auto"),
            ("bypass permissions on", "bypassPermissions"),
        ];
        let lines = self.lines();
        let last = lines.iter().rposition(|l| !l.is_empty())?;
        let from = last.saturating_sub(13);
        let tail = &lines[from..=last];
        let at = tail.iter().rposition(|l| l.starts_with('❯'))?;
        tail[at + 1..].iter().find_map(|l| {
            let t = l.trim_start();
            if !(t.starts_with('⏸') || t.starts_with('⏵')) {
                return None;
            }
            MODES
                .iter()
                .find(|(words, _)| t.contains(words))
                .map(|(_, mode)| *mode)
        })
    }

    /// What the screen shows, for `cli`. Only the last rows count: what scrolled up is history.
    pub fn classify(&self, cli: Cli) -> Prompt {
        let lines = self.lines();
        let last = lines.iter().rposition(|l| !l.is_empty());
        let Some(last) = last else {
            return Prompt::Unknown;
        };
        let from = last.saturating_sub(13);
        let tail = &lines[from..=last];
        let input = input_box(tail, cli);
        if is_dialog(tail, &input) {
            return Prompt::Dialog;
        }
        if tail.iter().any(|l| l.contains("esc to interrupt")) {
            return Prompt::Busy;
        }
        let marker = match cli {
            Cli::Claude => '❯',
            Cli::Codex => '›',
        };
        // The input box is the last line that starts with the marker, and nothing under it but a rule and a footer.
        let Some(at) = tail.iter().rposition(|l| l.starts_with(marker)) else {
            return Prompt::Unknown;
        };
        // Claude Code wraps a long text, or a line of `[Image #n]`, onto rows indented under the marker (issue 156), and a paste of
        // several lines keeps them: those rows belong to the box when its shape is certain (`input_box`, every row under the
        // marker's indented or blank). Otherwise the marker's row alone, as always for Codex (`input_box` is that row).
        let indented = |l: &String| l.is_empty() || l.starts_with(' ');
        let rows = if !input.is_empty()
            && input.start == at
            && tail[at + 1..input.end].iter().all(indented)
        {
            input.len()
        } else {
            1
        };
        // A prompt has at most a rule and a short footer under its box. `input_box` allows a longer one, as it only says which rows
        // are the person's own text.
        if tail.len() - at - rows > 3 {
            return Prompt::Unknown;
        }
        if tail[at + 1..].iter().any(|l| {
            let t = l.trim_start();
            t.starts_with(marker) || t.starts_with("❯ ") || t.starts_with("› ")
        }) {
            return Prompt::Unknown;
        }
        // The box's text, its rows trimmed and joined by a space, compared without being built.
        let text = std::iter::once(&tail[at][marker.len_utf8()..])
            .chain(tail[at + 1..at + rows].iter().map(String::as_str))
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .enumerate()
            .flat_map(|(i, t)| (i > 0).then_some(' ').into_iter().chain(t.chars()));
        let starts = |prefix: &str| text.clone().take(prefix.chars().count()).eq(prefix.chars());
        let placeholder = text.clone().next().is_none()
            || match cli {
                Cli::Claude => starts("Try \""),
                Cli::Codex => text.clone().eq("Ask Codex to do anything".chars()),
            };
        if placeholder {
            Prompt::Idle
        } else {
            Prompt::Typing
        }
    }

    /// The CLI has finished starting, `prompt` being this screen's reading (`classify`): at its prompt, and for Codex with its
    /// whole footer under it (`gpt-5.5 low · ~/repo`, `← for agents · ? for shortcuts`). Codex 0.167 first draws the same
    /// prompt with a bare footer ("? for shortcuts") while it reads its configuration, and may then replace it with a
    /// folder-access dialog (issue 147).
    pub fn started(&self, cli: Cli, prompt: Prompt) -> bool {
        if !matches!(prompt, Prompt::Idle | Prompt::Typing) {
            return false;
        }
        match cli {
            Cli::Claude => true,
            Cli::Codex => {
                let lines = self.lines();
                lines
                    .iter()
                    .rposition(|l| l.starts_with('›'))
                    .is_some_and(|at| lines[at + 1..].iter().any(|l| l.contains(" · ")))
            }
        }
    }
}

/// Whether the last rows show a dialog. Only what a dialog draws counts: a key hint ("Esc to cancel", "Press enter to
/// confirm") or the cursor on a numbered choice. A question alone ("Would you like to run the tests?") is what a reply
/// ends with as often as a dialog starts with, so it proves nothing; and the input box at the bottom (`input`, from
/// `input_box`) holds the person's own text (or a paste), which is never a dialog whatever it says.
fn is_dialog(tail: &[String], input: &std::ops::Range<usize>) -> bool {
    // The key hints in any case: the CLIs write "Press Enter" and "Press enter" in different dialogs.
    const KEYS: &[&str] = &[
        "esc to cancel",
        "enter to confirm",
        "enter to select",
        "enter to continue",
        // Codex's update prompt: "enter continue · esc skip".
        "enter continue",
        "esc skip",
    ];
    let shown: Vec<&str> = tail
        .iter()
        .enumerate()
        .filter(|(i, _)| !input.contains(i))
        .map(|(_, l)| l.as_str())
        .collect();
    if shown.iter().any(|l| {
        let lower = l.to_ascii_lowercase();
        KEYS.iter().any(|k| lower.contains(k))
    }) {
        return true;
    }
    // A numbered choice: the cursor on one option (`❯ 1. Yes`, `› 2. Skip`: a markdown list in a reply never has it), and
    // another option of another number beside it, above or under.
    let option = |t: &str| -> Option<char> {
        let mut chars = t.chars();
        let d = chars.next().filter(|c| ('1'..='9').contains(c))?;
        chars.as_str().starts_with(". ").then_some(d)
    };
    let cursor = shown.iter().find_map(|l| {
        let t = l.trim_start().strip_prefix(['❯', '›'])?;
        option(t.trim_start())
    });
    cursor.is_some_and(|d| {
        shown
            .iter()
            .any(|l| option(l.trim_start()).is_some_and(|o| o != d))
    })
}

/// The rows of the input box at the bottom of `tail`, when its shape is certain; empty otherwise (everything is then read).
/// Claude Code draws it between two rules, the prompt marker at the start of its first row, a footer under it. Codex draws
/// its marker at the start of a row; a numbered option (`› 1. Yes`) is a dialog's cursor, never the box.
fn input_box(tail: &[String], cli: Cli) -> std::ops::Range<usize> {
    let is_rule = |l: &str| l.chars().count() >= 3 && l.chars().all(|c| c == '─');
    match cli {
        Cli::Claude => {
            let Some(close) = tail.iter().rposition(|l| is_rule(l)) else {
                return 0..0;
            };
            let Some(open) = tail[..close].iter().rposition(|l| is_rule(l)) else {
                return 0..0;
            };
            if tail.len() - close > 5 || !tail.get(open + 1).is_some_and(|l| l.starts_with('❯')) {
                return 0..0;
            }
            open + 1..close
        }
        Cli::Codex => {
            let Some(at) = tail.iter().rposition(|l| l.starts_with('›')) else {
                return 0..0;
            };
            let option = tail[at]['›'.len_utf8()..]
                .trim_start()
                .split_once(". ")
                .is_some_and(|(n, _)| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()));
            if option {
                return 0..0;
            }
            // Only the marker's row: what is under it may be the box's next rows or a footer, and a footer can carry
            // a dialog's key hint.
            at..at + 1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn screen_of(text: &str) -> Screen {
        let mut s = Screen::new(30, 100);
        s.feed(text.replace('\n', "\r\n").as_bytes());
        s
    }

    const RULE: &str = "────────────────────────────────────────────────";

    fn claude(prompt: &str, footer: &str, above: &str) -> String {
        format!("{above}\n{RULE}\n❯{prompt}\n{RULE}\n  {footer}")
    }

    #[test]
    fn claude_at_an_empty_prompt_is_idle() {
        let s = screen_of(&claude(
            "",
            "⏸ manual mode on · ? for shortcuts · ← for agents",
            "⏺ Plain reply.\n✻ Cooked for 0s",
        ));
        assert_eq!(s.classify(Cli::Claude), Prompt::Idle);
    }

    #[test]
    fn the_footer_says_claude_codes_mode_under_the_input_box() {
        let s = screen_of(&claude(
            "",
            "⏵⏵ accept edits on (shift+tab to cycle) · ← 1 agent",
            "⏺ ok",
        ));
        assert_eq!(s.claude_mode(), Some("acceptEdits"));
        let s = screen_of(&claude("", "⏸ manual mode on · ? for shortcuts", "⏺ ok"));
        assert_eq!(s.claude_mode(), Some("manual"));
        let s = screen_of(&claude("", "⏸ plan mode on", "⏺ ok"));
        assert_eq!(s.claude_mode(), Some("plan"));
        // An answer that says the words, above the input box, is not the footer.
        let s = screen_of(&claude(
            "",
            "? for shortcuts",
            "⏺ bypass permissions on is risky",
        ));
        assert_eq!(s.claude_mode(), None);
    }

    #[test]
    fn claude_with_text_in_the_box_is_typing_not_idle() {
        let s = screen_of(&claude(" half a sentence", "⏸ manual mode on", "⏺ ok"));
        assert_eq!(s.classify(Cli::Claude), Prompt::Typing);
    }

    #[test]
    fn claude_with_a_box_that_wraps_onto_several_rows_is_still_typing() {
        // Claude Code 2.1.311 (issue 156): a sentence, then two pasted images, wrap the box onto a second row.
        let wrapped = "❯ Here are three screenshots of what I see, tell me what differs: [Image #9]\n  [Image #10]";
        let footer = "~/repo Haiku 5.5\n  ⏸ manual mode on";
        assert_eq!(
            screen_of(&claude(&wrapped[3..], footer, "⏺ ok")).classify(Cli::Claude),
            Prompt::Typing
        );
        // Lines of a paste, a blank one among them.
        let lines = format!("⏺ ok\n{RULE}\n❯ first line\n\n  third line\n{RULE}\n  {footer}");
        assert_eq!(screen_of(&lines).classify(Cli::Claude), Prompt::Typing);
        // The placeholder of an empty box, wrapped in a narrow terminal: idle.
        let hint =
            format!("⏺ ok\n{RULE}\n❯ Try \"how does\n  src/main.rs work?\"\n{RULE}\n  {footer}");
        assert_eq!(screen_of(&hint).classify(Cli::Claude), Prompt::Idle);
        // Under a running turn, the box may wrap too.
        let busy = format!(
            "· Marinating… (1s)\n{RULE}\n❯ queued words that go on\n  and on\n{RULE}\n  esc to interrupt"
        );
        assert_eq!(screen_of(&busy).classify(Cli::Claude), Prompt::Busy);
    }

    #[test]
    fn rows_under_the_marker_count_only_when_the_box_shape_is_certain() {
        // A row that is not indented under the marker: not the box's, the layout is not one the reader knows.
        let footer = "~/repo Haiku 5.5\n  ⏸ manual mode on";
        let odd = format!("⏺ ok\n{RULE}\n❯ some text\nnot indented\n{RULE}\n  {footer}");
        assert_eq!(screen_of(&odd).classify(Cli::Claude), Prompt::Unknown);
        let indented = format!("⏺ ok\n{RULE}\n❯ some text\n  indented\n{RULE}\n  {footer}");
        assert_eq!(screen_of(&indented).classify(Cli::Claude), Prompt::Typing);
        // No closing rule: the rows under the marker are not known to be the box.
        let open = "⏺ ok\n❯ some text\n  more\n  and more\n  ⏸ manual mode on\n  ? for shortcuts";
        assert_eq!(screen_of(open).classify(Cli::Claude), Prompt::Unknown);
        // Too many rows under the box's closing rule.
        let tall = format!("⏺ ok\n{RULE}\n❯ text\n  more\n{RULE}\n  a\n  b\n  c");
        assert_eq!(screen_of(&tall).classify(Cli::Claude), Prompt::Unknown);
    }

    #[test]
    fn claude_working_is_busy_even_with_an_empty_box() {
        let s = screen_of(&claude(
            "",
            "⏸ manual mode on · esc to interrupt · ← for agents",
            "· Marinating… (1s · ↓ 14 tokens)",
        ));
        assert_eq!(s.classify(Cli::Claude), Prompt::Busy);
    }

    #[test]
    fn a_dialog_wins_over_the_old_prompt_still_on_screen() {
        let s = screen_of(
            "❯ SCENARIO:perm run it\n⏺ Probing\n────\n Bash command\n ./probe.sh perm\n This command requires approval\n Do you want to proceed?\n ❯ 1. Yes\n   2. Yes, and don’t ask again\n   3. No\n Esc to cancel · Tab to amend",
        );
        assert_eq!(s.classify(Cli::Claude), Prompt::Dialog);
    }

    #[test]
    fn a_numbered_choice_alone_is_a_dialog() {
        let s = screen_of("question?\n ❯ 1. Red\n   2. Blue");
        assert_eq!(s.classify(Cli::Claude), Prompt::Dialog);
    }

    #[test]
    fn codex_idle_busy_and_dialog() {
        let idle = screen_of("• OK\n  Worked for 2s\n› Ask Codex to do anything\n  GPT low · /tmp\n  ← for agents · ? for shortcuts");
        assert_eq!(idle.classify(Cli::Codex), Prompt::Idle);
        let busy = screen_of("› Count to 40\nWorking (0s • esc to interrupt)\n› Ask Codex to do anything\n  GPT low · /tmp");
        assert_eq!(busy.classify(Cli::Codex), Prompt::Busy);
        let dialog = screen_of("• Running touch x\n  Would you like to run the following command?\n  $ touch x\n› 1. Yes, proceed (y)\n  2. Yes, and don't ask again (p)\n  3. No, and tell Codex what to do differently (esc)\n  Press enter to confirm or esc to cancel");
        assert_eq!(dialog.classify(Cli::Codex), Prompt::Dialog);
        let typing = screen_of("• OK\n› half typed\n  GPT low · /tmp");
        assert_eq!(typing.classify(Cli::Codex), Prompt::Typing);
    }

    #[test]
    fn a_question_in_a_reply_is_not_a_dialog() {
        let s = screen_of(
            "• Done. What would you like to do next?\n› Ask Codex to do anything\n  GPT low · /tmp",
        );
        assert_eq!(s.classify(Cli::Codex), Prompt::Idle);
        // A reply that ends on the very words a dialog asks with, above an empty box: still an idle prompt.
        let claude_reply = screen_of(&claude(
            "",
            "⏸ manual mode on · ? for shortcuts",
            "⏺ All 12 files are fixed.\n  Would you like to run the full test suite now?\n  Do you want to commit it too? (y/n)\n✻ Cooked for 3s",
        ));
        assert_eq!(claude_reply.classify(Cli::Claude), Prompt::Idle);
        let codex_reply = screen_of(
            "• Done.\nWould you like to run the full test suite now?\nDo you trust this result?\n› Ask Codex to do anything\n  GPT low · /tmp",
        );
        assert_eq!(codex_reply.classify(Cli::Codex), Prompt::Idle);
        // The person's own text in the box, whatever it says, is typing: never a dialog.
        let pasted = screen_of(&claude(
            " Do you want to proceed? ❯ 1. Yes Esc to cancel",
            "⏸ manual mode on",
            "⏺ ok",
        ));
        assert_eq!(pasted.classify(Cli::Claude), Prompt::Typing);
        let pasted_lines = screen_of(&format!(
            "⏺ ok\n{RULE}\n❯ Would you like to\n  ❯ 1. Yes\n  2. No\n  Press enter to confirm\n{RULE}\n  ⏸ manual mode on"
        ));
        // (Not idle either: a cursor-like row under the marker is a layout the reader does not know.)
        assert_ne!(pasted_lines.classify(Cli::Claude), Prompt::Dialog);
        let codex_pasted =
            screen_of("• Done.\n› Would you like to run it? ❯ 1. Yes\n  GPT low · /tmp");
        assert_eq!(codex_pasted.classify(Cli::Codex), Prompt::Typing);
        // The same question with a dialog's evidence under it is a dialog.
        let real = screen_of(&format!(
            "⏺ ok\n{RULE}\n Would you like to run the full test suite now?\n ❯ 1. Yes\n   2. No\n\n Enter to select · Esc to cancel"
        ));
        assert_eq!(real.classify(Cli::Claude), Prompt::Dialog);
    }

    #[test]
    fn the_real_permission_prompt_fixture_is_a_dialog() {
        let text = include_str!("../../fixtures/hooks/pty-screen-permission-prompt.txt");
        let s = screen_of(text.split_once("=====\n").map_or(text, |(_, t)| t));
        assert_eq!(s.classify(Cli::Claude), Prompt::Dialog);
    }

    #[test]
    fn the_cursor_on_a_later_option_is_still_a_dialog() {
        // codex-cli's update prompt with the cursor moved to "Skip", and its own key hint.
        let update = screen_of("  ✨ Update available · 0.167.1 → 0.999.0\n  1. Update now (runs `brew upgrade --cask codex`)\n› 2. Skip\n  3. Skip until next version");
        assert_eq!(update.classify(Cli::Codex), Prompt::Dialog);
        let last = screen_of(" Pick one\n   1. Red\n   2. Blue\n ❯ 3. Green");
        assert_eq!(last.classify(Cli::Claude), Prompt::Dialog);
        let hint = screen_of("  ✨ Update available\n  Release notes\n  enter continue · esc skip");
        assert_eq!(hint.classify(Cli::Codex), Prompt::Dialog);
        // One numbered line alone, under a cursor, is no choice.
        let alone = screen_of("• Done.\n› 1. only this");
        assert_ne!(alone.classify(Cli::Codex), Prompt::Dialog);
    }

    #[test]
    fn codex_start_up_screens_are_dialogs_never_a_prompt() {
        // codex-cli 0.167.1, as it draws them: the update check (its first choice runs `brew upgrade`) and the sign-in.
        let update = screen_of("  ✨ Update available · 0.167.1 → 0.999.0\n  Release notes: https://github.com/openai/codex/releases/latest\n› 1. Update now (runs `brew upgrade --cask codex`)\n  2. Skip\n  3. Skip until next version\n  enter continue · esc skip");
        assert_eq!(update.classify(Cli::Codex), Prompt::Dialog);
        let sign_in = screen_of("› Ask Codex to do anything\n  Welcome to Codex, OpenAI's command-line coding agent\n> 1. Sign in with ChatGPT\n  2. Sign in with Device Code\n  Press enter to continue");
        assert_eq!(sign_in.classify(Cli::Codex), Prompt::Dialog);
    }

    #[test]
    fn a_cli_has_started_once_its_prompt_is_the_real_one() {
        let started = |s: &Screen, cli| s.started(cli, s.classify(cli));
        // codex-cli 0.167.1 (issue 147): the prompt with a bare footer while it starts, which may turn into a dialog.
        let loading = screen_of(
            "  >_ OpenAI Codex (v0.167.1)\n     /tmp/repo\n\n\n\n› Ask Codex to do anything\n\n\n  ? for shortcuts",
        );
        assert_eq!(loading.classify(Cli::Codex), Prompt::Idle);
        assert!(!started(&loading, Cli::Codex));
        let ready = screen_of("  /review - review any changes and find issues\n\n\n› Ask Codex to do anything\n\n  gpt-5.5 low · /tmp/repo\n  ← for agents · ? for shortcuts");
        assert_eq!(ready.classify(Cli::Codex), Prompt::Idle);
        assert!(started(&ready, Cli::Codex));
        let restricted = screen_of("  Folder access\n  /tmp/repo\n\n  Config, hooks, and exec policies from untrusted folders stay disabled. Opening will not change saved trust.\n\n› 1. Open restricted\n  2. Back to Agent Command Center\n\n  enter continue · esc back");
        assert_eq!(restricted.classify(Cli::Codex), Prompt::Dialog);
        assert!(!started(&restricted, Cli::Codex));
        let trust = screen_of("  Folder access\n  /tmp/repo\n\n  Trust this folder? Codex can read, edit, and run files here. Your trust decision will be saved.\n\n› 1. Trust and continue\n  2. Back to Agent Command Center\n\n  enter continue · esc back");
        assert_eq!(trust.classify(Cli::Codex), Prompt::Dialog);
        assert!(!started(&trust, Cli::Codex));
        // Claude Code: its first prompt is the real one.
        let claude_idle = screen_of(&claude("", "? for shortcuts", "⏺ Plain reply."));
        assert!(started(&claude_idle, Cli::Claude));
        assert!(!started(&Screen::new(10, 40), Cli::Claude));
    }

    #[test]
    fn an_empty_or_unknown_screen_is_never_idle() {
        assert_eq!(Screen::new(10, 40).classify(Cli::Claude), Prompt::Unknown);
        let s = screen_of("Loading…\nplease wait");
        assert_eq!(s.classify(Cli::Codex), Prompt::Unknown);
    }

    #[test]
    fn cursor_moves_and_erases_rewrite_the_box_like_the_cli_does() {
        let mut s = Screen::new(10, 40);
        s.feed(b"first\r\nsecond\r\nthird");
        // Up one line, column 1, erase to the end of the display, then redraw.
        s.feed(b"\x1b[1A\x1b[1G\x1b[0Jredrawn");
        assert_eq!(s.lines()[..3], ["first", "redrawn", ""]);
    }

    #[test]
    fn the_screen_scrolls_and_keeps_the_last_rows() {
        let mut s = Screen::new(3, 10);
        s.feed(b"a\r\nb\r\nc\r\nd");
        assert_eq!(s.lines(), ["b", "c", "d"]);
    }

    #[test]
    fn utf8_split_across_feeds_is_assembled() {
        let mut s = Screen::new(3, 10);
        let bytes = "❯ é".as_bytes();
        s.feed(&bytes[..2]);
        s.feed(&bytes[2..]);
        assert_eq!(s.lines()[0], "❯ é");
    }

    #[test]
    fn bracketed_paste_and_the_alternate_screen_are_tracked() {
        let mut s = Screen::new(5, 20);
        assert!(!s.bracketed_paste());
        s.feed(b"main\x1b[?1049h\x1b[?2004halt");
        assert!(s.bracketed_paste());
        assert_eq!(s.lines()[0], "alt");
        s.feed(b"\x1b[?1049l");
        assert_eq!(s.lines()[0], "main");
        s.feed(b"\x1b[?2004l");
        assert!(!s.bracketed_paste());
    }

    #[test]
    fn startup_queries_are_answered_by_the_engine() {
        let mut s = Screen::new(10, 40);
        s.feed(b"ab\x1b[6n\x1b[c\x1b]11;?\x1b\\\x1b[?2026$p\x1bP$qm\x1b\\");
        let r = String::from_utf8(s.take_replies()).unwrap();
        assert!(r.contains("\x1b[1;3R"), "{r:?}");
        assert!(r.contains("\x1b[?62;c"));
        assert!(r.contains("\x1b]11;rgb:"));
        assert!(r.contains("\x1b[?2026;0$y"));
        assert!(r.contains("\x1bP0$r"));
        assert!(s.take_replies().is_empty());
    }

    #[test]
    fn a_string_that_never_ends_does_not_swallow_the_screen() {
        let mut s = Screen::new(5, 20);
        s.feed(b"\x1b]0;title");
        s.feed(&[0x18]);
        s.feed(b"visible");
        assert_eq!(s.lines()[0], "visible");
        // Output of a hostile OSC is never written to the grid.
        s.feed(b"\x1b]52;c;ZXZpbA==\x07after");
        assert!(s.lines()[0].ends_with("after"));
        assert!(!s.text().contains("ZXZpbA"));
    }

    #[test]
    fn replies_are_bounded() {
        let mut s = Screen::new(5, 20);
        for _ in 0..2000 {
            s.feed(b"\x1b[6n");
        }
        assert!(s.take_replies().len() <= MAX_REPLIES);
    }

    #[test]
    fn resize_keeps_the_content_and_the_cursor_inside() {
        let mut s = Screen::new(10, 40);
        s.feed(b"hello\x1b[9;39H");
        s.resize(5, 20);
        assert_eq!(s.size(), (5, 20));
        assert_eq!(s.lines()[0], "hello");
        s.feed(b"x");
    }
}
