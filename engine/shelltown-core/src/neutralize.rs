//! Neutralization of any text coming from a hostile source, and masking of detected secrets.
//!
//! Pattern-based masking is approximate and proves nothing: it reduces accidental leaks (F36). It never applies
//! to the decision surface (F13).

/// Mark that replaces a detected secret (PROTOCOL.md, section 4).
pub const SECRET_MARK: &str = "[secret masked]";

/// Maximum length of a string sequence (OSC, DCS…) before handing control back to the text: a hostile program must
/// not be able to swallow all its output by never terminating a sequence.
const MAX_STRING_SEQUENCE: usize = 64 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    Text,
    Escape,
    /// `ESC (` and the like: one more character to consume.
    EscapeIntermediate,
    Csi,
    /// OSC, also terminated by BEL.
    Osc,
    /// OSC after an `ESC`, waiting for `\`.
    OscEscape,
    /// DCS, SOS, PM, APC: terminated by ST.
    Str,
    StrEscape,
}

/// Shared state machine: one character goes in, zero or one character comes out.
#[derive(Debug, Clone)]
struct Machine {
    state: State,
    length: usize,
}

fn is_removed_format(c: char) -> bool {
    matches!(c,
        '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{61c}' | '\u{e0000}'..='\u{e007f}' | '\u{fff9}'..='\u{fffb}')
}

impl Machine {
    fn new() -> Machine {
        Machine {
            state: State::Text,
            length: 0,
        }
    }

    fn enter(&mut self, state: State) {
        self.state = state;
        self.length = 0;
    }

    fn push(&mut self, c: char, out: &mut String) {
        match self.state {
            State::Text => match c {
                '\u{1b}' => self.enter(State::Escape),
                '\u{9b}' => self.enter(State::Csi),
                '\u{9d}' => self.enter(State::Osc),
                '\u{90}' | '\u{98}' | '\u{9e}' | '\u{9f}' => self.enter(State::Str),
                '\n' | '\t' => out.push(c),
                c if c.is_control() => {}
                c if is_removed_format(c) => {}
                c => out.push(c),
            },
            State::Escape => match c {
                '[' => self.enter(State::Csi),
                ']' => self.enter(State::Osc),
                'P' | 'X' | '^' | '_' => self.enter(State::Str),
                '(' | ')' | '*' | '+' | '-' | '.' | '/' | '#' | '%' | ' ' => {
                    self.enter(State::EscapeIntermediate);
                }
                '\u{1b}' => {}
                _ => self.enter(State::Text),
            },
            State::EscapeIntermediate => self.enter(State::Text),
            State::Csi => match c {
                '\u{20}'..='\u{3f}' => {}
                '\u{40}'..='\u{7e}' => self.enter(State::Text),
                '\u{1b}' => self.enter(State::Escape),
                _ => self.enter(State::Text),
            },
            State::Osc | State::Str => {
                self.length += c.len_utf8();
                match c {
                    '\u{7}' if self.state == State::Osc => self.enter(State::Text),
                    '\u{9c}' => self.enter(State::Text),
                    '\u{1b}' => {
                        self.state = if self.state == State::Osc {
                            State::OscEscape
                        } else {
                            State::StrEscape
                        };
                    }
                    '\n' => {
                        // A legitimate sequence has no raw line break: hand control back, without losing the line.
                        self.enter(State::Text);
                        out.push('\n');
                    }
                    _ if self.length > MAX_STRING_SEQUENCE => self.enter(State::Text),
                    _ => {}
                }
            }
            State::OscEscape | State::StrEscape => {
                self.enter(State::Text);
                if c != '\\' {
                    // `ESC` cut the sequence short: this character may open something else.
                    self.enter(State::Escape);
                    self.push(c, out);
                }
            }
        }
    }
}

/// Multi-line text (message, tool output). Escape sequences and control characters removed,
/// dangerous formatting Unicode too. Emoji joiners stay.
pub fn neutralize_text(input: &str) -> String {
    // Common case: nothing to remove, no character-by-character copy.
    if input
        .chars()
        .all(|c| (!c.is_control() || c == '\n' || c == '\t') && !is_removed_format(c))
    {
        return input.to_string();
    }
    let mut machine = Machine::new();
    let mut out = String::with_capacity(input.len());
    for c in input.chars() {
        machine.push(c, &mut out);
    }
    out
}

fn is_invisible(c: char) -> bool {
    matches!(c,
        '\u{ad}' | '\u{34f}' | '\u{180e}' | '\u{200b}'..='\u{200f}' | '\u{2060}'..='\u{2064}' | '\u{206a}'..='\u{206f}' | '\u{feff}')
}

/// Name displayed on a single line: title, branch, project name. Every invisible character is removed.
pub fn neutralize_line(input: &str, max_chars: usize) -> String {
    let clean = neutralize_text(input);
    let mut out = String::with_capacity(clean.len().min(max_chars * 4));
    let mut count = 0;
    let mut pending_space = false;
    for c in clean.chars() {
        if is_invisible(c) {
            continue;
        }
        if c.is_whitespace() {
            pending_space = !out.is_empty();
            continue;
        }
        if pending_space {
            if count >= max_chars {
                break;
            }
            out.push(' ');
            count += 1;
            pending_space = false;
        }
        if count >= max_chars {
            break;
        }
        out.push(c);
        count += 1;
    }
    out
}

/// Cuts to `max` characters, never in the middle of a character.
pub fn clip_chars(s: &str, max: usize) -> &str {
    match s.char_indices().nth(max) {
        Some((i, _)) => &s[..i],
        None => s,
    }
}

/// Replaces the home folder prefix with `~`, only at the start of a path (PROTOCOL.md, section 4).
pub fn home_to_tilde(text: &str, home: &str) -> String {
    if home.is_empty() || !text.contains(home) {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    let mut previous: Option<char> = None;
    while let Some(at) = rest.find(home) {
        let before = rest[..at].chars().last().or(previous);
        let after = rest[at + home.len()..].chars().next();
        let starts_path = !before
            .is_some_and(|c| c == '/' || c == '.' || c == '-' || c == '_' || c.is_alphanumeric());
        let ends_path =
            !after.is_some_and(|c| c == '.' || c == '-' || c == '_' || c.is_alphanumeric());
        out.push_str(&rest[..at]);
        if starts_path && ends_path {
            out.push('~');
        } else {
            out.push_str(home);
        }
        previous = home.chars().last();
        rest = &rest[at + home.len()..];
    }
    out.push_str(rest);
    out
}

/// Result of masking.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Masked {
    pub text: String,
    /// Masked secrets.
    pub count: u64,
}

const fn token_table() -> [bool; 256] {
    let mut t = [false; 256];
    let mut i = 0;
    while i < 256 {
        let c = i as u8;
        t[i] = c.is_ascii_alphanumeric() || c == b'_' || c == b'-';
        i += 1;
    }
    t
}
static TOKEN: [bool; 256] = token_table();

fn is_token(b: u8) -> bool {
    TOKEN[b as usize]
}

/// Known token prefixes, with their minimum length after the prefix.
const PREFIXES: &[(&[u8], usize)] = &[
    (b"sk-ant-", 20),
    (b"sk-proj-", 20),
    (b"sk-svcacct-", 20),
    (b"sk-", 20),
    (b"ghp_", 20),
    (b"gho_", 20),
    (b"ghu_", 20),
    (b"ghs_", 20),
    (b"ghr_", 20),
    (b"github_pat_", 20),
    (b"glpat-", 16),
    (b"xoxb-", 10),
    (b"xoxp-", 10),
    (b"xoxa-", 10),
    (b"xoxr-", 10),
    (b"xoxs-", 10),
    (b"xapp-", 10),
    (b"sk_live_", 10),
    (b"sk_test_", 10),
    (b"rk_live_", 10),
    (b"rk_test_", 10),
    (b"whsec_", 10),
    (b"AIza", 30),
    (b"npm_", 30),
    (b"pypi-AgE", 30),
    (b"hf_", 30),
    (b"dop_v1_", 30),
];

/// Key names whose value is a secret. The name must end with one of them: `secret_manager` does not count.
const KEY_SUFFIXES: &[&str] = &[
    "password",
    "passwd",
    "pwd",
    "passphrase",
    "secret",
    "token",
    "api_key",
    "apikey",
    "api-key",
    "access_key",
    "accesskey",
    "secret_key",
    "secretkey",
    "private_key",
    "privatekey",
    "auth_key",
    "credential",
    "credentials",
    "authorization",
];

fn looks_random(value: &[u8]) -> bool {
    let mut digit = false;
    let mut upper = false;
    let mut lower = false;
    let mut symbol = false;
    for &b in value {
        match b {
            b'0'..=b'9' => digit = true,
            b'A'..=b'Z' => upper = true,
            b'a'..=b'z' => lower = true,
            b'_' | b'-' => {}
            _ => symbol = true,
        }
    }
    digit || (upper && lower) || (symbol && (upper || lower))
}

fn find_subslice(haystack: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    if from >= haystack.len() {
        return None;
    }
    haystack[from..]
        .windows(needle.len())
        .position(|w| w == needle)
        .map(|p| p + from)
}

fn run_end(b: &[u8], start: usize, ok: impl Fn(u8) -> bool) -> usize {
    let mut j = start;
    while j < b.len() && ok(b[j]) {
        j += 1;
    }
    j
}

fn match_prefix_token(b: &[u8], i: usize) -> Option<usize> {
    for (prefix, min) in PREFIXES {
        if b[i..].starts_with(prefix) {
            let start = i + prefix.len();
            let end = run_end(b, start, is_token);
            if end - start >= *min && looks_random(&b[start..end]) {
                return Some(end);
            }
        }
    }
    if b[i..].starts_with(b"SG.") {
        let is_b64 = |c: u8| is_token(c);
        let first = run_end(b, i + 3, is_b64);
        if first - (i + 3) >= 16 && first < b.len() && b[first] == b'.' {
            let second = run_end(b, first + 1, is_b64);
            if second - (first + 1) >= 16 {
                return Some(second);
            }
        }
    }
    if b[i..].starts_with(b"AKIA") || b[i..].starts_with(b"ASIA") {
        let end = run_end(b, i + 4, |c| c.is_ascii_uppercase() || c.is_ascii_digit());
        if end - (i + 4) == 16 && (end == b.len() || !is_token(b[end])) {
            return Some(end);
        }
    }
    if b[i..].starts_with(b"eyJ") {
        let first = run_end(b, i, is_token);
        if first - i >= 10
            && first < b.len()
            && b[first] == b'.'
            && b[first + 1..].starts_with(b"eyJ")
        {
            let second = run_end(b, first + 1, is_token);
            if second < b.len() && b[second] == b'.' {
                let third = run_end(b, second + 1, is_token);
                if third - (second + 1) >= 8 {
                    return Some(third);
                }
            }
        }
    }
    None
}

/// Masks a `key=value` or `key: value` value. `at` is the position of the `=` or the `:`.
fn match_key_value(b: &[u8], at: usize) -> Option<(usize, usize)> {
    // Walk back to the key name.
    let mut end = at;
    while end > 0 && b[end - 1] == b' ' {
        end -= 1;
    }
    if end > 0 && (b[end - 1] == b'"' || b[end - 1] == b'\'') {
        end -= 1;
    }
    let mut start = end;
    while start > 0 && is_token(b[start - 1]) && end - start < 64 {
        start -= 1;
    }
    if start == end {
        return None;
    }
    let key = std::str::from_utf8(&b[start..end])
        .ok()?
        .to_ascii_lowercase();
    if !KEY_SUFFIXES.iter().any(|s| key.ends_with(s)) {
        return None;
    }
    // The value.
    let mut v = at + 1;
    while v < b.len() && b[v] == b' ' {
        v += 1;
    }
    if v >= b.len() {
        return None;
    }
    let quote = matches!(b[v], b'"' | b'\'').then_some(b[v]);
    if quote.is_some() {
        v += 1;
    }
    let stop = |c: u8| match quote {
        Some(q) => c != q && c != b'\n',
        None => !matches!(
            c,
            b' ' | b'\t'
                | b'\n'
                | b'\r'
                | b','
                | b';'
                | b'"'
                | b'\''
                | b')'
                | b']'
                | b'}'
                | b'&'
                | b'>'
        ),
    };
    let end_value = run_end(b, v, stop);
    let word = &b[v..end_value];
    // `Authorization: Bearer xxx`, `Basic xxx`: the secret is the next word.
    if key.ends_with("authorization")
        && matches!(
            word,
            b"Bearer" | b"bearer" | b"Basic" | b"basic" | b"Token" | b"token"
        )
    {
        let mut next = end_value;
        while next < b.len() && b[next] == b' ' {
            next += 1;
        }
        let tail = run_end(b, next, |c| {
            is_token(c) || matches!(c, b'.' | b'~' | b'+' | b'/' | b'=')
        });
        return (tail - next >= 6).then_some((next, tail));
    }
    if word.len() < 8 {
        return None;
    }
    if matches!(word[0], b'$' | b'{' | b'<' | b'[' | b'(' | b'%') || word.contains(&b'(') {
        return None;
    }
    looks_random(word).then_some((v, end_value))
}

fn match_url_password(b: &[u8], colon: usize) -> Option<(usize, usize)> {
    // `colon` points at the `:` of `://`.
    let user_start = colon + 3;
    let user_end = run_end(b, user_start, |c| {
        !matches!(c, b'/' | b':' | b'@' | b' ' | b'\n' | b'?' | b'#')
    });
    if user_end >= b.len() || b[user_end] != b':' {
        return None;
    }
    let pass_start = user_end + 1;
    let pass_end = run_end(b, pass_start, |c| {
        !matches!(c, b'/' | b'@' | b' ' | b'\n' | b'?' | b'#')
    });
    if pass_end >= b.len() || b[pass_end] != b'@' || pass_end == pass_start {
        return None;
    }
    Some((pass_start, pass_end))
}

/// Detects and masks the secrets of a text. Idempotent. Never panics, whatever the input.
pub fn mask_secrets(text: &str) -> Masked {
    let b = text.as_bytes();
    let n = b.len();
    let mut ranges: Vec<(usize, usize)> = Vec::new();
    let mut i = 0;
    while i < n {
        let c = b[i];
        match c {
            b'-' if b[i..].starts_with(b"-----BEGIN ") => {
                let line_end = run_end(b, i, |x| x != b'\n');
                let header = &b[i..line_end];
                if find_subslice(header, b"PRIVATE KEY-----", 0).is_some() {
                    let end = match find_subslice(b, b"-----END ", line_end) {
                        Some(found) => run_end(b, found + 9, |x| x != b'\n'),
                        None => n,
                    };
                    ranges.push((i, end));
                    i = end;
                    continue;
                }
            }
            b':' if b[i..].starts_with(b"://") => {
                if let Some(range) = match_url_password(b, i) {
                    ranges.push(range);
                    i = range.1;
                    continue;
                }
            }
            b'=' | b':' => {
                if let Some(range) = match_key_value(b, i) {
                    ranges.push(range);
                    i = range.1;
                    continue;
                }
            }
            b'B' | b'b'
                if (i == 0 || !is_token(b[i - 1]))
                    && (b[i..].starts_with(b"Bearer ") || b[i..].starts_with(b"bearer ")) =>
            {
                let start = i + 7;
                let end = run_end(b, start, |x| {
                    is_token(x) || matches!(x, b'.' | b'~' | b'+' | b'/' | b'=')
                });
                if end - start >= 16 {
                    ranges.push((start, end));
                    i = end;
                    continue;
                }
            }
            _ => {}
        }
        if is_token(c) && (i == 0 || !is_token(b[i - 1])) {
            if let Some(end) = match_prefix_token(b, i) {
                ranges.push((i, end));
                i = end;
                continue;
            }
        }
        i += 1;
    }
    if ranges.is_empty() {
        return Masked {
            text: text.to_string(),
            count: 0,
        };
    }
    let mut out = String::with_capacity(n);
    let mut cursor = 0;
    let mut count = 0;
    for (start, end) in ranges {
        if start < cursor {
            continue;
        }
        out.push_str(text.get(cursor..start).unwrap_or(""));
        out.push_str(SECRET_MARK);
        cursor = end;
        count += 1;
    }
    out.push_str(text.get(cursor..).unwrap_or(""));
    Masked { text: out, count }
}
