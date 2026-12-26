//! Agent memories (issue #31): pure parsing, no disk, no database. Anything that comes from a file or a database row is hostile:
//! a memory can contain any text, including injected text. This module bounds it, neutralizes it and masks secrets; the client
//! shows plain text only.
//!
//! Claude Code format (seen on a development machine, not officially documented, so read with care):
//! `<claude home>/projects/<encoded dir>/memory/` holds `MEMORY.md` (the index) and one `.md` per memory, with a YAML header
//! `name`, `description` and `metadata.type`.
use crate::fingerprint::sha256_hex;
use crate::neutralize::{clip_chars, mask_secrets, neutralize_line, neutralize_text};

/// Text of a memory or an index, in characters.
const MAX_TEXT_CHARS: usize = 16_000;
/// Bytes read from a memory file: a bigger file is skipped, never read whole.
pub const MAX_FILE_BYTES: u64 = 256 * 1024;
/// Memories returned per provider.
pub const MAX_ENTRIES: usize = 200;
const MAX_HEADER_BYTES: usize = 4 * 1024;

/// Folder name Claude Code derives from a working directory: every UTF-16 unit outside `[A-Za-z0-9]` becomes `-`
/// (`replace(/[^a-zA-Z0-9]/g, "-")`). Past 200 characters Claude Code cuts the name and appends a digest: see
/// [`claude_dir_matches`].
pub fn encode_claude_dir(cwd: &str) -> String {
    let mut out = String::with_capacity(cwd.len());
    for unit in cwd.encode_utf16() {
        match u8::try_from(unit) {
            Ok(b) if b.is_ascii_alphanumeric() => out.push(char::from(b)),
            _ => out.push('-'),
        }
    }
    out
}

const LONG_DIR: usize = 200;

/// Is this folder of `projects/` the one of this working directory? Exact, or, for a very long path, the same first 200
/// characters followed by a digest.
pub fn claude_dir_matches(name: &str, cwd: &str) -> bool {
    let enc = encode_claude_dir(cwd);
    if name == enc {
        return true;
    }
    enc.len() > LONG_DIR && name.len() > LONG_DIR && name.starts_with(&enc[..LONG_DIR])
}

/// Cuts a text to [`MAX_TEXT_CHARS`], never in the middle of a character. Returns the text and whether it was cut.
fn bound_text(s: &str) -> (String, bool) {
    let clipped = clip_chars(s, MAX_TEXT_CHARS);
    (clipped.to_string(), clipped.len() < s.len())
}

/// Memory text ready for the client: control characters and dangerous formatting removed, secrets masked, size bounded.
pub fn clean_body(raw: &str) -> (String, bool) {
    // Bound before masking: a 256 KB file does not cost a full masking pass.
    let (cut, was_cut) = bound_text(&neutralize_text(raw));
    let masked = mask_secrets(&cut).text;
    (masked, was_cut)
}

/// One line, with no formatting and no secret.
pub fn clean_line(raw: &str, max: usize) -> String {
    mask_secrets(&neutralize_line(raw, max)).text
}

/// A Claude Code memory, parsed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClaudeMemory {
    pub name: Option<String>,
    pub description: Option<String>,
    /// `metadata.type` as written.
    pub kind: Option<String>,
    pub body: String,
}

/// The fields of a Markdown file's YAML header that Shelltown reads (memories, skills, commands). Values are raw: unquoted, block
/// scalars and plain multi-line values joined on one line, but not neutralized. The caller cleans what it shows.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Fields {
    pub name: Option<String>,
    pub description: Option<String>,
    /// `metadata.type` as written.
    pub kind: Option<String>,
    pub body: String,
}

/// Reads a header: the file starts with `---`, the header ends with a line `---` within [`MAX_HEADER_BYTES`]. `None`: no header
/// (or an unterminated or oversized one). Only top-level `name` and `description`, and `metadata.type`, are read.
pub(crate) fn frontmatter_fields(text: &str) -> Option<Fields> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut lines = text.split('\n');
    if lines.next()?.trim_end() != "---" {
        return None;
    }
    let mut header: Vec<&str> = Vec::new();
    let mut used = 0usize;
    let mut closed = false;
    for line in lines.by_ref() {
        let line = line.strip_suffix('\r').unwrap_or(line);
        if line == "---" {
            closed = true;
            break;
        }
        used += line.len() + 1;
        if used > MAX_HEADER_BYTES {
            return None;
        }
        header.push(line);
    }
    if !closed {
        return None;
    }
    let mut out = Fields {
        body: lines.collect::<Vec<_>>().join("\n"),
        ..Fields::default()
    };
    let mut i = 0;
    let mut in_metadata = false;
    let continues = |l: &str| l.starts_with(' ') || l.starts_with('\t');
    while i < header.len() {
        let line = header[i];
        i += 1;
        let indented = continues(line);
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let Some((key, value)) = trimmed.split_once(':') else {
            continue;
        };
        let key = key.trim();
        let mut value = value.trim().to_string();
        if !indented {
            in_metadata = key == "metadata";
        }
        // Folded or literal block, or a plain value carried over to the next lines: the indented lines that follow.
        let block = matches!(value.as_str(), ">" | "|" | ">-" | "|-" | ">+" | "|+");
        if block || (!indented && !value.is_empty() && !value.starts_with(['[', '{'])) {
            let mut parts: Vec<&str> = Vec::new();
            while i < header.len() && continues(header[i]) {
                parts.push(header[i].trim());
                i += 1;
            }
            if block {
                value = parts.join(" ");
            } else if !parts.is_empty() {
                value = format!("{value} {}", parts.join(" "));
            }
        }
        let value = unquote(&value);
        match (indented, in_metadata, key) {
            (false, _, "name") => out.name = Some(value),
            (false, _, "description") => out.description = Some(value),
            (true, true, "type") => out.kind = Some(value),
            _ => {}
        }
    }
    Some(out)
}

/// Parses a Claude Code memory file. `None`: no recognized header (unknown format or foreign file).
pub fn parse_claude_memory(text: &str) -> Option<ClaudeMemory> {
    let f = frontmatter_fields(text)?;
    if f.name.is_none() && f.description.is_none() && f.kind.is_none() {
        return None;
    }
    Some(ClaudeMemory {
        name: f.name,
        description: f.description,
        kind: f.kind,
        body: f.body,
    })
}

fn unquote(v: &str) -> String {
    let b = v.as_bytes();
    if b.len() >= 2 && b[0] == b'"' && b[b.len() - 1] == b'"' {
        let inner = &v[1..v.len() - 1];
        let mut out = String::with_capacity(inner.len());
        let mut chars = inner.chars();
        while let Some(c) = chars.next() {
            if c != '\\' {
                out.push(c);
                continue;
            }
            match chars.next() {
                Some('n' | 't') => out.push(' '),
                Some('"') => out.push('"'),
                Some('\\') => out.push('\\'),
                Some(other) => {
                    out.push('\\');
                    out.push(other);
                }
                None => out.push('\\'),
            }
        }
        return out;
    }
    if b.len() >= 2 && b[0] == b'\'' && b[b.len() - 1] == b'\'' {
        return v[1..v.len() - 1].replace("''", "'");
    }
    v.to_string()
}

/// Protocol type from `metadata.type`.
pub fn claude_kind(kind: Option<&str>) -> &'static str {
    match kind.map(str::trim) {
        Some("user") => "user",
        Some("feedback") => "feedback",
        Some("project") => "project",
        Some("reference") => "reference",
        _ => "other",
    }
}

/// Stable id of a memory: a digest of its origin, never a readable path.
pub fn memory_id(provider: &str, origin: &str) -> String {
    let h = sha256_hex(format!("{provider}\n{origin}").as_bytes());
    format!("mem_{}", &h[..16])
}

/// First non-empty line, for a one-line summary.
pub fn first_line(text: &str) -> &str {
    text.lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_like_claude_code() {
        assert_eq!(
            encode_claude_dir("/Users/ada/Code/atlas"),
            "-Users-ada-Code-atlas"
        );
        assert_eq!(encode_claude_dir("/tmp/a b.c_d"), "-tmp-a-b-c-d");
        // One UTF-16 unit per character of the basic plane, two for an emoji.
        assert_eq!(encode_claude_dir("/é/😀"), "-----");
        let long = format!("/{}", "a".repeat(300));
        assert!(claude_dir_matches(
            &format!("{}-hashhash", &encode_claude_dir(&long)[..200]),
            &long
        ));
        assert!(!claude_dir_matches("-other", &long));
        assert!(claude_dir_matches("-Users-ada", "/Users/ada"));
        // A neighbouring folder is never mistaken for it.
        assert!(!claude_dir_matches(
            "-Users-ada-atlas-nord",
            "/Users/ada/atlas"
        ));
    }

    #[test]
    fn parses_the_header_and_body() {
        let text = "---\nname: tests-avant-poussee\ndescription: \"Lancer la suite \\\"complète\\\" avant de pousser\"\nmetadata:\n  node_type: memory\n  type: feedback\n---\nCorps de la mémoire.\n\nSuite.\n";
        let m = parse_claude_memory(text).unwrap();
        assert_eq!(m.name.as_deref(), Some("tests-avant-poussee"));
        assert_eq!(
            m.description.as_deref(),
            Some("Lancer la suite \"complète\" avant de pousser")
        );
        assert_eq!(claude_kind(m.kind.as_deref()), "feedback");
        assert!(m.body.starts_with("Corps de la mémoire."));
    }

    #[test]
    fn folded_descriptions_and_crlf_work() {
        let text = "---\r\nname: x\r\ndescription: >\r\n  une ligne\r\n  repliée\r\nmetadata:\r\n  type: user\r\n---\r\ncorps";
        let m = parse_claude_memory(text).unwrap();
        assert_eq!(m.description.as_deref(), Some("une ligne repliée"));
        assert_eq!(m.kind.as_deref(), Some("user"));
    }

    #[test]
    fn unknown_formats_are_refused_not_guessed() {
        assert!(parse_claude_memory("Pas d'en-tête\n").is_none());
        assert!(parse_claude_memory("---\nname: sans fin\n").is_none());
        assert!(parse_claude_memory("---\nautre: chose\n---\ncorps").is_none());
        let huge = format!("---\nname: x\n{}\n---\n", "a: b\n".repeat(2_000));
        assert!(parse_claude_memory(&huge).is_none());
        assert_eq!(claude_kind(Some("inventé")), "other");
        assert_eq!(claude_kind(None), "other");
    }

    #[test]
    fn bodies_are_neutralized_masked_and_bounded() {
        let raw = format!(
            "a\u{1b}[31mb\nclé sk-ant-api03-{}\n{}",
            "A".repeat(40),
            "é".repeat(20_000)
        );
        let (text, cut) = clean_body(&raw);
        assert!(cut);
        assert!(!text.contains('\u{1b}'));
        assert!(!text.contains("sk-ant-api03"));
        assert!(text.chars().count() <= MAX_TEXT_CHARS + 20);
        let (short, cut) = clean_body("court");
        assert_eq!((short.as_str(), cut), ("court", false));
    }

    #[test]
    fn ids_do_not_show_paths() {
        let id = memory_id("claude", "/Users/ada/x/memory/a.md");
        assert!(id.starts_with("mem_") && id.len() == 20);
        assert!(!id.contains("Users"));
        assert_ne!(id, memory_id("codex", "/Users/ada/x/memory/a.md"));
    }
}
