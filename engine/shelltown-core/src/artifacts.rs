//! Claude artifacts (issue #70): the pages a session published on claude.ai with the `Artifact` tool, found in the transcript
//! the engine already holds.
//!
//! Pure and bounded. Nothing here fetches a page, reads a file or uses the person's credentials:
//! - a link is accepted only as `https://claude.ai/artifact/<id>` or `https://claude.ai/code/artifact/<id>`, `<id>` 8 to 64
//!   characters of `[A-Za-z0-9_-]`, followed by nothing but closing punctuation up to the next space. `http:`, another host
//!   (`claude.ai.evil.com`, `claude.ai@evil.com`, `claude.ai:443`), another path, a query, a fragment, `..`, `%`, a control or
//!   bidirectional character, an id too long: not an artifact. What leaves this module is the id: the link is rebuilt from it
//!   ([`Link::url`]);
//! - the engine checks a link again with [`parse_url`] before it opens it.
use crate::neutralize::{mask_secrets, neutralize_line};
use crate::protocol::*;
use serde_json::{Map, Value};

/// Length of an artifact id.
const ID_LEN: std::ops::RangeInclusive<usize> = 8..=64;
/// Text of one tool result (or input) that is searched, in bytes.
const SCAN_BYTES: usize = 256 * 1024;
/// Links read in one text.
const MAX_PER_TEXT: usize = 16;
/// Characters of a title.
pub const TITLE_MAX: usize = 200;
const HOST: &str = "https://claude.ai/";
/// The tool of Claude Code that publishes artifacts.
pub const TOOL: &str = "Artifact";

/// An artifact link by its parts, validated.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Link {
    /// `claude.ai/code/artifact/…` rather than `claude.ai/artifact/…`.
    code: bool,
    id: String,
}

impl Link {
    /// The link, rebuilt from its validated parts.
    pub fn url(&self) -> String {
        let code = if self.code { "code/" } else { "" };
        format!("{HOST}{code}artifact/{}", self.id)
    }
}

fn id_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-')
}

/// The link at the start of `rest` (the text after `https://claude.ai/`) and what follows its id.
fn read_one(rest: &str) -> Option<(Link, &str)> {
    let (code, rest) = match rest.strip_prefix("code/artifact/") {
        Some(r) => (true, r),
        None => (false, rest.strip_prefix("artifact/")?),
    };
    let end = rest.bytes().position(|b| !id_byte(b)).unwrap_or(rest.len());
    let (id, after) = rest.split_at(end);
    ID_LEN.contains(&id.len()).then(|| {
        (
            Link {
                code,
                id: id.to_string(),
            },
            after,
        )
    })
}

/// After an id, up to the next space: only punctuation that closes a sentence or a quote. `/x`, `?q`, `#f`, `.evil`, `%2e`,
/// a bidirectional or invisible character stuck to the id: the link is not one we can vouch for.
fn ends_cleanly(after: &str) -> bool {
    after.chars().take_while(|c| !c.is_whitespace()).all(|c| {
        matches!(
            c,
            ')' | ']' | '>' | '"' | '\'' | '`' | ',' | '.' | ';' | '!'
        )
    })
}

/// The character before `https://` must not glue the link to something else (`xhttps://…`, `evil.com/https://…`).
fn starts_cleanly(before: Option<char>) -> bool {
    before.is_none_or(|c| !(c.is_alphanumeric() || "/\\:.@%?#=&+-_~".contains(c)))
}

/// Every artifact link in a text, in order, without repeats. Searched as such (`https://claude.ai/`, lowercase).
pub fn find_links(text: &str) -> Vec<Link> {
    let text = &text[..text.floor_char_boundary(SCAN_BYTES)];
    let mut out: Vec<Link> = Vec::new();
    for (at, _) in text.match_indices(HOST) {
        if !starts_cleanly(text[..at].chars().next_back()) {
            continue;
        }
        let Some((link, after)) = read_one(&text[at + HOST.len()..]) else {
            continue;
        };
        if ends_cleanly(after) && !out.contains(&link) {
            out.push(link);
            if out.len() >= MAX_PER_TEXT {
                break;
            }
        }
    }
    out
}

/// A whole string that is exactly one artifact link, as [`Link::url`] writes it; `None` for anything else.
pub fn parse_url(url: &str) -> Option<Link> {
    let (link, after) = read_one(url.strip_prefix(HOST)?)?;
    (after.is_empty() && link.url() == url).then_some(link)
}

/// What an `Artifact` call did, as far as the deliverables go.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Call {
    /// A page was published: a new one, or a new version of `link` (`update`).
    Published {
        link: Link,
        title: Option<String>,
        update: bool,
    },
    /// The page was deleted.
    Deleted(Link),
}

/// Every string of a JSON value (keys aside).
fn strings<'a>(v: &'a Value, out: &mut Vec<&'a str>) {
    match v {
        Value::String(s) => out.push(s),
        Value::Array(a) => a.iter().for_each(|x| strings(x, out)),
        Value::Object(o) => o.values().for_each(|x| strings(x, out)),
        _ => {}
    }
}

/// The input of the call: the JSON the transcript reader kept as a code block (secrets masked). A cut input is not read.
fn input_of(t: &ToolBlock) -> Option<Map<String, Value>> {
    t.input.blocks.iter().find_map(|b| match b {
        ContentBlock::CodeBlock(c) if !c.truncated => serde_json::from_str::<Value>(&c.text)
            .ok()
            .and_then(|v| v.as_object().cloned()),
        _ => None,
    })
}

/// The texts of a tool result: its summary and its blocks.
fn result_texts(r: &ToolBlockResult) -> Vec<&str> {
    let mut texts: Vec<&str> = r.summary.iter().map(String::as_str).collect();
    for b in &r.blocks {
        match b {
            ContentBlock::CodeBlock(c) => texts.push(&c.text),
            ContentBlock::TextBlock(x) => texts.push(&x.text),
            _ => {}
        }
    }
    texts
}

/// Reads an `Artifact` call that succeeded. Only a publication (no `action`, or `publish`; not an asset upload) whose result
/// holds a valid link counts, and that link must not be one the input names for another reason (`type_url`, `from_url`, files
/// copied from another artifact): the published page is the one the result announces. A `delete` of a valid link removes it.
/// Every other action (`read`, `list`, `quickstart`…) prints links of pages this session did not publish: ignored.
pub fn read_call(t: &ToolBlock) -> Option<Call> {
    if t.name != TOOL || t.status != ToolBlockStatus::Done {
        return None;
    }
    let result = t.result.as_ref().filter(|r| !r.is_error)?;
    let input = input_of(t)?;
    let own = input.get("url").and_then(Value::as_str).map(parse_url);
    match input.get("action").and_then(Value::as_str) {
        None | Some("publish") => {}
        Some("delete") => return own.flatten().map(Call::Deleted),
        Some(_) => return None,
    }
    if input.get("asset").and_then(Value::as_bool) == Some(true) {
        return None;
    }
    let mut named: Vec<&str> = Vec::new();
    for (k, v) in &input {
        if k != "url" {
            strings(v, &mut named);
        }
    }
    let named: Vec<Link> = named.into_iter().flat_map(find_links).collect();
    let found: Vec<Link> = result_texts(result)
        .into_iter()
        .flat_map(find_links)
        .filter(|l| !named.contains(l))
        .collect();
    let update = matches!(own, Some(Some(_)));
    let link = match own {
        // An update names its page: the result must announce that one.
        Some(Some(own)) => found.into_iter().find(|l| *l == own)?,
        // A `url` that is not an artifact link: not a call we understand.
        Some(None) => return None,
        None => found.into_iter().next()?,
    };
    // Decoded from JSON, the title may carry again what the reader neutralised or masked in the text (`\u0007`): done again.
    let title = input
        .get("title")
        .and_then(Value::as_str)
        .map(|t| mask_secrets(&neutralize_line(t, TITLE_MAX)).text)
        .filter(|t| !t.is_empty());
    Some(Call::Published {
        link,
        title,
        update,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fmt::Write as _;

    const ID: &str = "Ab3dEf6hIj9kLm2nOp5qRs";
    const UUID: &str = "0f8e1c2a-4b6d-4e9f-8a1b-2c3d4e5f6a7b";

    fn one(text: &str) -> Option<String> {
        let found = find_links(text);
        assert!(found.len() <= 1, "{found:?}");
        found.first().map(Link::url)
    }

    #[test]
    fn both_forms_of_link_are_read_and_rebuilt() {
        let a = format!("https://claude.ai/artifact/{ID}");
        let b = format!("https://claude.ai/code/artifact/{UUID}");
        assert_eq!(
            one(&format!("Published report.html at {a} (Version 1)")),
            Some(a.clone())
        );
        assert_eq!(one(&format!("see {b}.")), Some(b.clone()));
        assert_eq!(one(&format!("({a})")), Some(a.clone()));
        assert_eq!(one(&format!("\"{a}\",")), Some(a.clone()));
        assert_eq!(one(&format!("`{a}`")), Some(a.clone()));
        assert_eq!(one(&a), Some(a.clone()));
        assert_eq!(parse_url(&a).map(|l| l.url()), Some(a));
        assert_eq!(parse_url(&b).map(|l| l.url()), Some(b));
    }

    #[test]
    fn a_link_that_is_not_exactly_an_artifact_is_ignored() {
        for hostile in [
            format!("http://claude.ai/artifact/{ID}"),
            format!("HTTPS://CLAUDE.AI/artifact/{ID}"),
            format!("https://claude.ai.evil.com/artifact/{ID}"),
            format!("https://claude.ai@evil.com/artifact/{ID}"),
            format!("https://claude.ai:443/artifact/{ID}"),
            format!("https://evil.com/claude.ai/artifact/{ID}"),
            format!("evil.com/claude.ai/artifact/{ID}"),
            format!("https://evil.com/https://claude.ai/artifact/{ID}"),
            format!("xhttps://claude.ai/artifact/{ID}"),
            format!("https://claude.ai/artifacts/{ID}"),
            format!("https://claude.ai/chat/{ID}"),
            format!("https://claude.ai//artifact/{ID}"),
            "https://claude.ai/artifact/../settings".to_string(),
            format!("https://claude.ai/artifact/{ID}/../../settings"),
            format!("https://claude.ai/artifact/%2e%2e/{ID}"),
            format!("https://claude.ai/artifact/{ID}%2f..%2f"),
            format!("https://claude.ai/artifact/{ID}?x=1"),
            format!("https://claude.ai/artifact/{ID}#top"),
            format!("https://claude.ai/artifact/{ID}.evil.com"),
            format!("https://claude.ai/artifact/{ID}:8080"),
            format!("https://claude.ai/artifact/{ID}\u{202e}lmth.exe"),
            format!("https://claude.ai/artifact/{ID}\u{200b}"),
            format!("https://claude.ai/artifact/{ID}\u{7}"),
            "https://claude.ai/artifact/Ab3d\u{202e}Ef6hIj9k".to_string(),
            format!("https://claude.ai/artifact/{ID}é"),
            "https://claude.ai/artifact/short".to_string(),
            format!("https://claude.ai/artifact/{}", "a".repeat(65)),
            "https://claude.ai/artifact/".to_string(),
        ] {
            assert_eq!(one(&hostile), None, "{hostile:?}");
            assert_eq!(parse_url(&hostile), None, "{hostile:?}");
        }
        // The longest id that passes.
        let max = format!("https://claude.ai/artifact/{}", "a".repeat(64));
        assert_eq!(one(&max), Some(max.clone()));
        // Trailing punctuation is accepted in a text, never in the link the engine opens.
        assert_eq!(
            parse_url(&format!("https://claude.ai/artifact/{ID}.")),
            None
        );
        assert_eq!(
            parse_url(&format!(" https://claude.ai/artifact/{ID}")),
            None
        );
    }

    #[test]
    fn a_text_gives_each_link_once_and_a_bounded_number() {
        let a = format!("https://claude.ai/artifact/{ID}");
        assert_eq!(find_links(&format!("{a} and again {a}")).len(), 1);
        let many = (0..40).fold(String::new(), |mut s, i| {
            write!(s, "https://claude.ai/artifact/link{i:0>8} ").unwrap();
            s
        });
        assert_eq!(find_links(&many).len(), MAX_PER_TEXT);
        // Beyond the scanned bytes, nothing is read.
        let far = format!("{}{a}", " ".repeat(SCAN_BYTES));
        assert!(find_links(&far).is_empty());
    }

    fn call(input: &str, result: &str, status: ToolBlockStatus, is_error: bool) -> ToolBlock {
        ToolBlock {
            kind: Default::default(),
            tool_use_id: Some("t".into()),
            tool_id: None,
            label: crate::label::LocalText::tool(TOOL),
            icon: crate::tools::classify_tool(TOOL).icon,
            mcp_server: None,
            name: TOOL.into(),
            status,
            started_at: Some(10),
            ended_at: Some(20),
            duration_ms: Some(10),
            output_timing: ToolBlockOutputTiming::FinalOnly,
            input: ToolBlockInput {
                summary: None,
                blocks: vec![ContentBlock::CodeBlock(CodeBlock {
                    kind: Default::default(),
                    language: Some("json".into()),
                    text: input.into(),
                    path: None,
                    truncated: false,
                    full_media: None,
                })],
            },
            result: Some(ToolBlockResult {
                is_error,
                summary: None,
                exit_code: None,
                interrupted: false,
                blocks: vec![ContentBlock::TextBlock(TextBlock {
                    kind: Default::default(),
                    format: TextBlockFormat::Plain,
                    text: result.into(),
                    truncated: false,
                    full_media: None,
                })],
                truncated: false,
                full_media: None,
            }),
        }
    }

    fn ok(input: &str, result: &str) -> Option<Call> {
        read_call(&call(input, result, ToolBlockStatus::Done, false))
    }

    fn published(id: &str, title: Option<&str>, update: bool) -> Call {
        Call::Published {
            link: parse_url(&format!("https://claude.ai/artifact/{id}")).unwrap(),
            title: title.map(str::to_string),
            update,
        }
    }

    #[test]
    fn a_publication_gives_its_link_and_title() {
        let result = format!(
            "Published page.html at https://claude.ai/artifact/{ID} (Version 1, version id 1-a)"
        );
        assert_eq!(
            ok(
                r#"{"file_path":"page.html","title":"Weekly report"}"#,
                &result
            ),
            Some(published(ID, Some("Weekly report"), false))
        );
        assert_eq!(
            ok(r#"{"action":"publish","file_path":"page.html"}"#, &result),
            Some(published(ID, None, false))
        );
        // A hostile title is one neutralised line: no control, no bidirectional character, no line break.
        let Some(Call::Published { title: Some(t), .. }) =
            ok("{\"title\":\"Report\\u202e\\n\\u0007 now\"}", &result)
        else {
            panic!("the title is kept");
        };
        assert!(t.starts_with("Report") && t.ends_with("now"), "{t:?}");
        assert!(
            !t.chars()
                .any(|c| c.is_control() || ('\u{202a}'..='\u{202e}').contains(&c)),
            "{t:?}"
        );
        assert_eq!(
            ok(r#"{"title":"   "}"#, &result),
            Some(published(ID, None, false))
        );
        let Some(Call::Published { title: Some(t), .. }) = ok(
            r#"{"title":"key ghp_0123456789abcdefghijABCDEFGHIJ012345"}"#,
            &result,
        ) else {
            panic!("the title is kept");
        };
        assert!(!t.contains("ghp_0123456789"), "a secret is masked: {t}");
        let long = format!(r#"{{"title":"{}"}}"#, "t".repeat(500));
        let Some(Call::Published { title: Some(t), .. }) = ok(&long, &result) else {
            panic!("a long title is cut");
        };
        assert!(t.chars().count() <= TITLE_MAX);
    }

    #[test]
    fn an_update_must_announce_the_page_it_names() {
        let link = format!("https://claude.ai/artifact/{ID}");
        let input = format!(r#"{{"url":"{link}","file_path":"page.html"}}"#);
        assert_eq!(
            ok(
                &input,
                &format!("Published page.html at {link} (Version 2)")
            ),
            Some(published(ID, None, true))
        );
        let other = "https://claude.ai/artifact/OtherPage000001";
        assert_eq!(ok(&input, &format!("Published page.html at {other}")), None);
        // A `url` that is not an artifact link is not followed.
        let input = r#"{"url":"https://evil.com/artifact/Ab3dEf6hIj9kLm2nOp5qRs"}"#;
        assert_eq!(ok(input, &format!("Published at {link}")), None);
    }

    #[test]
    fn the_links_the_input_names_are_not_the_published_page() {
        let ty = "https://claude.ai/artifact/TypeOfDashboard001";
        let new = format!("https://claude.ai/artifact/{ID}");
        let input = format!(r#"{{"type_url":"{ty}","title":"Board"}}"#);
        assert_eq!(
            ok(&input, &format!("Created from {ty} at {new}")),
            Some(published(ID, Some("Board"), false))
        );
        assert_eq!(ok(&input, &format!("Created from {ty}")), None);
        let input = format!(r#"{{"files":{{"a.js":{{"artifact":"{ty}","path":"a.js"}}}}}}"#);
        assert_eq!(
            ok(&input, &format!("{ty} then {new}")),
            Some(published(ID, None, false))
        );
    }

    #[test]
    fn only_a_successful_publication_counts() {
        let result = format!("https://claude.ai/artifact/{ID}");
        for action in ["read", "list", "quickstart", "open", "pin", "unpin"] {
            assert_eq!(
                ok(&format!(r#"{{"action":"{action}"}}"#), &result),
                None,
                "{action}"
            );
        }
        assert_eq!(ok(r#"{"asset":true,"file_path":"a.png"}"#, &result), None);
        assert_eq!(ok("not json", &result), None);
        assert_eq!(ok("[1,2]", &result), None);
        assert_eq!(ok("{}", "Publish refused: the page imitates a bank"), None);
        let input = r#"{"file_path":"a.html"}"#;
        for status in [
            ToolBlockStatus::Failed,
            ToolBlockStatus::Denied,
            ToolBlockStatus::Running,
            ToolBlockStatus::Interrupted,
        ] {
            assert_eq!(read_call(&call(input, &result, status, false)), None);
        }
        assert_eq!(
            read_call(&call(input, &result, ToolBlockStatus::Done, true)),
            None
        );
        let mut cut = call(input, &result, ToolBlockStatus::Done, false);
        if let ContentBlock::CodeBlock(c) = &mut cut.input.blocks[0] {
            c.truncated = true;
        }
        assert_eq!(read_call(&cut), None, "a cut input is not read");
        let mut other = call(input, &result, ToolBlockStatus::Done, false);
        other.name = "WebFetch".into();
        assert_eq!(read_call(&other), None);
    }

    #[test]
    fn a_deletion_names_a_valid_link() {
        let link = format!("https://claude.ai/artifact/{ID}");
        assert_eq!(
            ok(
                &format!(r#"{{"action":"delete","url":"{link}"}}"#),
                "Deleted."
            ),
            Some(Call::Deleted(parse_url(&link).unwrap()))
        );
        assert_eq!(
            ok(
                r#"{"action":"delete","url":"https://claude.ai/artifact/x"}"#,
                "Deleted."
            ),
            None
        );
        assert_eq!(ok(r#"{"action":"delete"}"#, "Deleted."), None);
    }
}
