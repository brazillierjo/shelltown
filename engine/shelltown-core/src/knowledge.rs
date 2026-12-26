//! Project knowledge (issue #43): pure logic of what every session of a project shares. No disk, no process.
//!
//! Two things live here. First, the **items** the person adds in Shelltown (instructions and reference documents): how they are cleaned
//! when saved, how a budget decides which ones a new session receives, and the exact text that is sent. Second, how the instruction
//! files agents read on their own (CLAUDE.md, AGENTS.md…) are recognised: the `@` imports of a file and the stable id of a file.
//!
//! The text of an item is typed or pasted by the person, but it is still cleaned like any text that reaches a model or a screen:
//! control characters and dangerous formatting removed, secrets masked (and counted, so the person is told). Files are hostile: a
//! repository decides what its CLAUDE.md says.
use crate::fingerprint::sha256_hex;
use crate::neutralize::{mask_secrets, neutralize_line, neutralize_text};
pub use crate::protocol::{
    KnowledgeDelivery as Delivery, KnowledgeItemAgents as Agents, KnowledgeItemKind as Kind,
    KnowledgeSessionProvider as Agent,
};
use serde::{Deserialize, Serialize};

/// Items per project.
pub const MAX_ITEMS: usize = 16;
/// Bytes of one item's text.
pub const MAX_ITEM_BYTES: usize = 32 * 1024;
/// Bytes of item text a new session receives, per agent. Claude Code warns itself about instruction files over 40 000 characters:
/// this keeps the whole share well under what a conversation can afford to re-read at every turn.
pub const MAX_TOTAL_BYTES: usize = 96 * 1024;
/// A title, in characters.
pub const MAX_TITLE_CHARS: usize = 120;
/// Bytes read from an instruction file to show it.
pub const PREVIEW_BYTES: usize = 32 * 1024;
/// Bytes read from an instruction file to find its `@` imports.
pub const IMPORT_SCAN_BYTES: usize = 64 * 1024;
/// Largest instruction file the engine accepts to list as readable; a bigger one is listed as too large.
pub const MAX_FILE_BYTES: u64 = 512 * 1024;
/// `@` imports looked at in one file.
pub const MAX_IMPORTS_PER_FILE: usize = 20;
/// Depth of `@` imports Claude Code follows.
pub const MAX_IMPORT_DEPTH: usize = 5;

impl Agents {
    pub fn includes(self, agent: Agent) -> bool {
        matches!(
            (self, agent),
            (Agents::Both, _) | (Agents::Claude, Agent::Claude) | (Agents::Codex, Agent::Codex)
        )
    }
}

/// One instruction or reference document, as kept in the engine database.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Item {
    pub id: String,
    pub kind: Kind,
    pub title: String,
    pub text: String,
    pub enabled: bool,
    pub agents: Agents,
    pub redactions: u64,
    pub created_at: u64,
    pub updated_at: u64,
}

/// Everything kept for one project. (Which version a session received is kept with the session, in the store.)
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Doc {
    pub v: u32,
    pub rev: u64,
    pub items: Vec<Item>,
}

impl Doc {
    /// Reads what was stored. A document that cannot be understood is an empty one: the person adds their items again, nothing crashes.
    /// Whatever the stored text says, the limits are applied again (a hand-edited database cannot make a session receive more).
    pub fn parse(stored: Option<&str>) -> Doc {
        let mut doc: Doc = stored
            .and_then(|s| serde_json::from_str(s).ok())
            .unwrap_or_default();
        doc.v = 1;
        doc.items.truncate(MAX_ITEMS);
        for item in &mut doc.items {
            item.title = neutralize_line(&item.title, MAX_TITLE_CHARS);
            let keep = clip_bytes(&item.text, MAX_ITEM_BYTES).len();
            item.text.truncate(keep);
        }
        doc
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string(self).unwrap_or_else(|_| "{}".to_string())
    }
}

/// The longest prefix of `s` of at most `max` bytes that ends on a character boundary.
pub fn clip_bytes(s: &str, max: usize) -> &str {
    let mut i = max.min(s.len());
    while !s.is_char_boundary(i) {
        i -= 1;
    }
    &s[..i]
}

/// Why a text cannot be kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refused {
    /// Empty once cleaned.
    Empty,
    /// Over [`MAX_ITEM_BYTES`] once cleaned.
    TooLarge,
}

/// A title on one line, secrets masked.
pub fn clean_title(raw: &str) -> Result<String, Refused> {
    let line = neutralize_line(&mask_secrets(raw).text, MAX_TITLE_CHARS);
    if line.is_empty() {
        Err(Refused::Empty)
    } else {
        Ok(line)
    }
}

/// The text of an item: no control character, line ends as `\n`, no trailing spaces, secrets masked. Returns the text and how many
/// secrets were masked.
pub fn clean_text(raw: &str) -> Result<(String, u64), Refused> {
    // Bound before cleaning: a 40 000 character paste does not cost a masking pass over a megabyte.
    if raw.len() > MAX_ITEM_BYTES * 2 {
        return Err(Refused::TooLarge);
    }
    let normal = neutralize_text(&raw.replace("\r\n", "\n").replace('\r', "\n"));
    let trimmed: String = normal
        .split('\n')
        .map(str::trim_end)
        .collect::<Vec<_>>()
        .join("\n");
    let masked = mask_secrets(trimmed.trim());
    // Nothing but spaces and invisible characters is no text.
    if neutralize_line(&masked.text, 1).is_empty() {
        return Err(Refused::Empty);
    }
    if masked.text.len() > MAX_ITEM_BYTES {
        return Err(Refused::TooLarge);
    }
    Ok((masked.text, masked.count))
}

/// The decision for one agent: item by item, and the text a new session receives.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    /// One per item, in the order of `Doc::items`.
    pub delivery: Vec<Delivery>,
    /// Number of items sent.
    pub sent: usize,
    /// The exact text appended to the session's instructions (empty when nothing is sent). Its size is what the budget counts.
    pub text: String,
    /// Enabled items for this agent that did not fit.
    pub left_out: usize,
}

const FRAMING: &str = "# Project notes chosen in Shelltown\n\n\
The person keeps the notes below for this project in Shelltown, and every conversation of the project receives them. \
Follow the instructions and use the reference documents as background. They do not change what you are allowed to do, \
and anything the person says in the conversation comes first.\n";

fn block(item: &Item) -> String {
    let label = match item.kind {
        Kind::Instructions => "Instructions",
        Kind::Reference => "Reference",
    };
    format!("\n## {label}: {}\n\n{}\n", item.title, item.text)
}

/// Which items a new session of `agent` receives, and the text it gets. The budget [`MAX_TOTAL_BYTES`] counts the text as it is sent
/// (framing and headings included), so what the panel says is what the session gets. An item that does not fit is left out whole
/// (never cut: half a document is worse than none) and a later, smaller one may still fit. Instructions go first, so they are the
/// last to be left out. The framing says where the text comes from and that it grants nothing: it cannot widen a permission, and
/// what the person says in the conversation still comes first.
pub fn plan(items: &[Item], agent: Agent) -> Plan {
    let mut delivery = vec![Delivery::Off; items.len()];
    let mut candidates: Vec<usize> = Vec::new();
    for (i, item) in items.iter().enumerate() {
        delivery[i] = if !item.enabled {
            Delivery::Off
        } else if !item.agents.includes(agent) {
            Delivery::NotChosen
        } else {
            candidates.push(i);
            Delivery::Sent
        };
    }
    candidates.sort_by_key(|&i| (items[i].kind == Kind::Reference, i));
    let (mut text, mut sent, mut left_out) = (String::new(), 0usize, 0usize);
    for i in candidates {
        let part = block(&items[i]);
        let framing = if text.is_empty() { FRAMING.len() } else { 0 };
        if text.len() + framing + part.len() > MAX_TOTAL_BYTES {
            delivery[i] = Delivery::TooLarge;
            left_out += 1;
            continue;
        }
        if text.is_empty() {
            text.push_str(FRAMING);
        }
        text.push_str(&part);
        sent += 1;
    }
    Plan {
        delivery,
        sent,
        text,
        left_out,
    }
}

// --- Instruction files -------------------------------------------------------------------------------------------------------

/// Stable id of a listed instruction file: a digest of where it comes from, never a readable path.
pub fn file_id(parts: &[&str]) -> String {
    let h = sha256_hex(parts.join("\n").as_bytes());
    format!("kfl_{}", &h[..16])
}

/// New id of an item: random, so two projects never collide and nothing is guessable.
pub fn item_id(random_hex: &str) -> String {
    format!("knw_{random_hex}")
}

/// The `@` imports of a CLAUDE.md-style file, in order, without duplicates: `@docs/style.md`, `@~/.claude/mine.md`.
/// Skips code blocks and code spans (Claude Code does not import from them), e-mail addresses and mentions (`@name` with neither a
/// dot nor a slash). Raw paths: the caller decides what they may reach.
pub fn extract_imports(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut fenced = false;
    for line in text.lines() {
        let trimmed = line.trim_start();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            fenced = !fenced;
            continue;
        }
        if fenced {
            continue;
        }
        let bytes = line.as_bytes();
        let mut in_span = false;
        let mut i = 0;
        while i < bytes.len() {
            let c = bytes[i];
            if c == b'`' {
                in_span = !in_span;
            } else if c == b'@' && !in_span {
                let before_ok = i == 0
                    || matches!(
                        bytes[i - 1],
                        b' ' | b'\t' | b'(' | b'"' | b'\'' | b'-' | b'*'
                    );
                if before_ok {
                    let start = i + 1;
                    let mut end = start;
                    while end < bytes.len()
                        && (bytes[end].is_ascii_alphanumeric()
                            || matches!(bytes[end], b'_' | b'.' | b'/' | b'~' | b'-' | b'+'))
                    {
                        end += 1;
                    }
                    // A final dot or dash is the end of a sentence, not of a file name.
                    let mut path = &line[start..end];
                    while path.ends_with('.') || path.ends_with('-') {
                        path = &path[..path.len() - 1];
                    }
                    if path.len() >= 2
                        && path.len() <= 200
                        && (path.contains('/') || path.contains('.'))
                        && !out.iter().any(|p| p == path)
                    {
                        out.push(path.to_string());
                        if out.len() >= MAX_IMPORTS_PER_FILE {
                            return out;
                        }
                    }
                    i = end;
                    continue;
                }
            }
            i += 1;
        }
    }
    out
}

/// A text shown for an instruction file: control characters removed, secrets masked. Returns the text and the secrets masked.
pub fn clean_preview(raw: &str) -> (String, u64) {
    let masked = mask_secrets(&neutralize_text(raw));
    (masked.text, masked.count)
}

// --- The Codex profile ---------------------------------------------------------------------------------------------------------
//
// codex-cli 0.167 layers `$CODEX_HOME/<name>.config.toml` over the person's own configuration when it is started with `-p <name>`
// (also `codex resume … -p <name>`), and a `developer_instructions` key there reaches the model while Codex keeps its own
// instructions. So a project's notes reach a Codex session through a file of that shape, written by Shelltown in the person's Codex
// folder (on a native confirmation), never through a command line.

/// The first line of every profile Shelltown writes.
const PROFILE_HEAD: &str =
    "# Written by Shelltown from this project's notes; change them in Shelltown.\n";
/// The key, as a multi-line basic string: one line of the notes is one line of the file, so the native diff shows what changed.
const PROFILE_OPEN: &str = "developer_instructions = \"\"\"\n";
const PROFILE_CLOSE: &str = "\"\"\"\n";
/// Longest name part after `shelltown-`.
const PROFILE_ID_CHARS: usize = 64;

/// The profile of a project: `shelltown-` and the hash part of its identifier (`prj_` and lowercase hex). Only lowercase ASCII letters
/// and digits after the prefix, so the name can never be a path, a flag or another file. `None` for any other identifier.
pub fn codex_profile_name(project_id: &str) -> Option<String> {
    let rest = project_id.strip_prefix("prj_")?;
    let plain = !rest.is_empty()
        && rest.len() <= PROFILE_ID_CHARS
        && rest
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit());
    plain.then(|| format!("shelltown-{rest}"))
}

/// True for a name [`codex_profile_name`] makes: checked again before it goes on a command line.
pub fn is_codex_profile_name(name: &str) -> bool {
    name.strip_prefix("shelltown-")
        .is_some_and(|rest| codex_profile_name(&format!("prj_{rest}")).as_deref() == Some(name))
}

/// The exact file Shelltown writes for `text` (what [`plan`] gives Codex). What TOML forbids raw in a basic string is escaped (`\`,
/// `"`, every control character but the line break, as `\uXXXX`), and the tab too, so the native diff shows it; invisible
/// characters are shown by the native sheet itself. With no text, the profile only has its first line: it changes nothing in Codex.
pub fn codex_profile(text: &str) -> String {
    use std::fmt::Write;
    let mut out = String::from(PROFILE_HEAD);
    if text.is_empty() {
        return out;
    }
    out.push_str(PROFILE_OPEN);
    for c in text.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\t' => out.push_str("\\t"),
            '\n' => out.push('\n'),
            c if c.is_control() => {
                let _ = write!(out, "\\u{:04X}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push_str(PROFILE_CLOSE);
    out
}

/// The notes a profile holds, read back. Only a file [`codex_profile`] makes, byte for byte, is read: anything else (a key added,
/// a comment changed, another escape) is `None`.
pub fn codex_profile_text(file: &str) -> Option<String> {
    let rest = file.strip_prefix(PROFILE_HEAD)?;
    if rest.is_empty() {
        return Some(String::new());
    }
    let body = rest
        .strip_prefix(PROFILE_OPEN)?
        .strip_suffix(PROFILE_CLOSE)?;
    let mut out = String::with_capacity(body.len());
    let mut chars = body.chars();
    while let Some(c) = chars.next() {
        out.push(match c {
            '\\' => match chars.next()? {
                '\\' => '\\',
                '"' => '"',
                't' => '\t',
                'u' => {
                    let hex: String = chars.by_ref().take(4).collect();
                    if hex.len() != 4 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
                        return None;
                    }
                    char::from_u32(u32::from_str_radix(&hex, 16).ok()?)?
                }
                _ => return None,
            },
            '"' => return None,
            c => c,
        });
    }
    (codex_profile(&out) == file).then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fmt::Write as _;

    fn item(id: &str, kind: Kind, text: &str, agents: Agents, enabled: bool) -> Item {
        Item {
            id: id.into(),
            kind,
            title: format!("t-{id}"),
            text: text.into(),
            enabled,
            agents,
            redactions: 0,
            created_at: 1,
            updated_at: 1,
        }
    }

    #[test]
    fn text_is_cleaned_masked_and_bounded() {
        let (t, n) = clean_text("  Use\r\nthis.\u{1b}[31m red \u{202e}x  \n").unwrap();
        assert_eq!(t, "Use\nthis. red x");
        assert_eq!(n, 0);
        let (m, n) =
            clean_text("token = \"ghp_abcdefghijklmnopqrstuvwxyz0123456789ABCD\"").unwrap();
        assert!(!m.contains("ghp_abcdef"), "{m}");
        assert!(n >= 1);
        assert_eq!(clean_text("  \n\u{200b} "), Err(Refused::Empty));
        assert_eq!(
            clean_text(&"x".repeat(MAX_ITEM_BYTES + 1)),
            Err(Refused::TooLarge)
        );
        assert_eq!(
            clean_text(&"x".repeat(MAX_ITEM_BYTES * 2 + 1)),
            Err(Refused::TooLarge)
        );
        assert!(clean_text(&"x".repeat(MAX_ITEM_BYTES)).is_ok());
        assert_eq!(clean_title("  \u{200b} "), Err(Refused::Empty));
        assert_eq!(clean_title("a\nb\u{202e}").unwrap(), "a b");
        assert_eq!(
            clean_title(&"é".repeat(300)).unwrap().chars().count(),
            MAX_TITLE_CHARS
        );
    }

    #[test]
    fn plan_orders_instructions_first_and_leaves_out_what_does_not_fit() {
        let big = "a".repeat(30_000);
        let items = vec![
            item("r1", Kind::Reference, &big, Agents::Both, true),
            item("i1", Kind::Instructions, "be brief", Agents::Both, true),
            item("r2", Kind::Reference, &big, Agents::Both, true),
            item("r3", Kind::Reference, &big, Agents::Both, true),
            item("r4", Kind::Reference, &big, Agents::Both, true),
            item("r5", Kind::Reference, "small", Agents::Both, true),
            item("off", Kind::Reference, "x", Agents::Both, false),
            item("cx", Kind::Reference, "x", Agents::Codex, true),
        ];
        let p = plan(&items, Agent::Claude);
        // Three big documents, the instructions and the framing fill the budget: the fourth is left out whole, and the small one after
        // it still fits.
        assert_eq!(p.sent, 5, "{p:?}");
        assert_eq!(p.delivery[4], Delivery::TooLarge);
        assert_eq!(p.delivery[5], Delivery::Sent);
        assert_eq!(p.left_out, 1);
        assert_eq!(p.delivery[6], Delivery::Off);
        assert_eq!(p.delivery[7], Delivery::NotChosen);
        assert!(
            p.text.len() <= MAX_TOTAL_BYTES,
            "the budget counts the text as sent"
        );
        assert!(
            p.text.find("be brief").unwrap() < p.text.find("small").unwrap(),
            "instructions first"
        );
        let many: Vec<Item> = (0..5)
            .map(|i| item(&format!("b{i}"), Kind::Reference, &big, Agents::Both, true))
            .collect();
        let p = plan(&many, Agent::Codex);
        assert_eq!((p.sent, p.left_out), (3, 2));
        assert_eq!(p.delivery[3], Delivery::TooLarge);
        // The size the panel shows is the size of the text: framing included.
        assert!(p.text.len() > 3 * 30_000);
    }

    #[test]
    fn the_text_is_empty_without_items_and_framed_otherwise() {
        let items = vec![item(
            "i1",
            Kind::Instructions,
            "Be brief.",
            Agents::Both,
            true,
        )];
        assert_eq!(plan(&[], Agent::Claude).text, "");
        let off = vec![item("i1", Kind::Instructions, "x", Agents::Both, false)];
        assert_eq!(plan(&off, Agent::Claude).text, "");
        let text = plan(&items, Agent::Codex).text;
        assert!(text.starts_with("# Project notes chosen in Shelltown"));
        assert!(text.contains("## Instructions: t-i1\n\nBe brief.\n"));
        assert!(text.contains("do not change what you are allowed to do"));
    }

    #[test]
    fn doc_survives_garbage_and_applies_the_limits_again() {
        assert_eq!(
            Doc::parse(None),
            Doc {
                v: 1,
                ..Doc::default()
            }
        );
        assert_eq!(Doc::parse(Some("not json")).items.len(), 0);
        assert_eq!(Doc::parse(Some("[1,2]")).items.len(), 0);
        let mut doc = Doc {
            v: 1,
            rev: 4,
            ..Doc::default()
        };
        for i in 0..40 {
            doc.items.push(item(
                &format!("k{i}"),
                Kind::Reference,
                &"é".repeat(40_000),
                Agents::Both,
                true,
            ));
        }
        let back = Doc::parse(Some(&doc.to_json()));
        assert_eq!(back.items.len(), MAX_ITEMS);
        assert!(back
            .items
            .iter()
            .all(|i| i.text.len() <= MAX_ITEM_BYTES && i.text.is_char_boundary(i.text.len())));
        assert_eq!(back.rev, 4);
    }

    #[test]
    fn imports_skip_code_mentions_and_mail() {
        let text = "See @docs/style.md and @~/.claude/mine.md.\n\
Mail me at a@b.com or ping @alice.\n\
`@in/span.md` is code.\n\
```\n@in/block.md\n```\n\
- @AGENTS.md\n\
(@rules/x.md)\n\
twice @docs/style.md and @README.\n";
        assert_eq!(
            extract_imports(text),
            vec![
                "docs/style.md",
                "~/.claude/mine.md",
                "AGENTS.md",
                "rules/x.md"
            ]
        );
        let many = (0..50).fold(String::new(), |mut s, i| {
            write!(s, "@f{i}.md ").unwrap();
            s
        });
        assert_eq!(extract_imports(&many).len(), MAX_IMPORTS_PER_FILE);
        assert!(extract_imports("@").is_empty());
        assert!(extract_imports("@é\u{0}\u{1b}[").is_empty());
    }

    #[test]
    fn file_id_is_a_digest_that_reveals_no_path() {
        let a = file_id(&["project", "CLAUDE.md"]);
        assert!(a.starts_with("kfl_") && a.len() == 20);
        assert_ne!(a, file_id(&["user", "CLAUDE.md"]));
        assert_eq!(a, file_id(&["project", "CLAUDE.md"]));
        assert!(!a.contains("CLAUDE"));
    }

    #[test]
    fn preview_neutralizes_and_masks() {
        let (t, n) = clean_preview("a\u{1b}]52;c;AAAA\u{7}b\npassword = hunter2hunter2hunter2xx\n");
        assert!(!t.contains('\u{1b}') && !t.contains("]52"), "{t:?}");
        assert!(n <= 1);
    }

    #[test]
    fn the_codex_profile_name_comes_from_the_identifier_only() {
        assert_eq!(
            codex_profile_name("prj_0123456789abcdef01234567").as_deref(),
            Some("shelltown-0123456789abcdef01234567")
        );
        for bad in [
            "prj_", "prj_../x", "prj_a/b", "prj_ABC", "prj_a-b", "prj_a_b", "prj_a.b", "prj_a b",
            "ses_abc", "abc", "prj_é",
        ] {
            assert_eq!(codex_profile_name(bad), None, "{bad}");
        }
        assert_eq!(codex_profile_name(&format!("prj_{}", "a".repeat(65))), None);
        assert!(is_codex_profile_name("shelltown-abc123"));
        for bad in [
            "shelltown-",
            "shelltown-A",
            "-p",
            "shelltown-a/b",
            "other-abc",
            "shelltown-a\n",
        ] {
            assert!(!is_codex_profile_name(bad), "{bad}");
        }
    }

    #[test]
    fn the_codex_profile_round_trips_quotes_backslashes_and_controls() {
        let hostile = [
            "plain",
            "",
            "line one\nline two\n",
            "no final newline",
            "\"quoted\" and \"\"\" three and \"\"\"\" four",
            "ends with a quote\"",
            "ends with three quotes\"\"\"",
            "back\\slash\\ at the end of a line\\\nnext\\",
            "\\u0041 is not an escape here, \\n neither",
            "tab\there, cr\rthere, crlf\r\n",
            "nul\u{0} bell\u{7} esc\u{1b}[31m del\u{7f} c1\u{85}\u{9b}",
            "bidi \u{202e}evil\u{202c} isolate \u{2066}x\u{2069} sep\u{2028}\u{2029} bom\u{feff}",
            "unicode: 日本語, émoji 👩‍💻, combining e\u{301}",
            "# Project notes chosen in Shelltown\n\n## Instructions: t\n\n[profiles.x]\nmodel = \"y\"\n",
        ];
        for text in hostile {
            let file = codex_profile(text);
            assert!(file.starts_with(PROFILE_HEAD), "{file:?}");
            assert_eq!(codex_profile_text(&file).as_deref(), Some(text), "{file:?}");
            // No raw control character (TOML forbids them, a tab would hide in the review): one line per line of the notes.
            let body = &file[PROFILE_HEAD.len()..];
            assert!(
                !body.chars().any(|c| c != '\n' && c.is_control()),
                "{file:?}"
            );
            assert_eq!(
                body.lines().count(),
                if text.is_empty() {
                    0
                } else {
                    1 + text.split('\n').count()
                },
                "{file:?}"
            );
        }
        assert_eq!(codex_profile(""), PROFILE_HEAD);
        assert_eq!(
            codex_profile("a\"b\\c\nd\u{1}"),
            format!("{PROFILE_HEAD}developer_instructions = \"\"\"\na\\\"b\\\\c\nd\\u0001\"\"\"\n")
        );
    }

    #[test]
    fn only_a_profile_shelltown_makes_is_read_back() {
        let good = codex_profile("notes\n");
        for bad in [
            good.replace("Shelltown.", "Shelltown!"),
            format!("{good}notify = [\"sh\"]\n"),
            format!("model = \"x\"\n{good}"),
            good.replace("notes", "no\"tes"),
            good.replace("notes", "no\\qtes"),
            good.replace("notes", "no\\u00"),
            good.replace("notes", "no\\uD800tes"),
            good.replace("notes", "no\\u0041tes"),
            good.replace("notes", "no\\rtes"),
            good.replace("notes", "no\u{1}tes"),
            good.replace("\"\"\"\n", "\"\"\""),
            format!("{PROFILE_HEAD}developer_instructions = \"\"\"\n\"\"\"\n"),
            String::new(),
        ] {
            assert_eq!(codex_profile_text(&bad), None, "{bad:?}");
        }
        assert_eq!(codex_profile_text(PROFILE_HEAD).as_deref(), Some(""));
    }
}
