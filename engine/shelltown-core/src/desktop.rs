//! Tolerant reading of the Claude Desktop index, `Application Support/Claude/claude-code-sessions/<account>/<org>/`.
//!
//! Desktop's internal, undocumented format: we only read what is needed for display (transcript identifier,
//! archived or not, title), unknown fields are ignored and nothing is ever written there. These files can be modified by
//! any process of the user: they decide no authorization (F24), only what Shelltown shows.
//! Titles are untrusted content, neutralized like all the others.
use crate::neutralize::{mask_secrets, neutralize_line};
use crate::sessionfile::is_strict_uuid;
use serde::Deserialize;
use serde_json::Value;
use std::collections::{HashMap, HashSet};

/// Maximum size of one index file read.
pub const FILE_MAX: u64 = 8 * 1024 * 1024;
/// Total read in one pass: beyond it, the remaining files count as unreadable (the index is then not judged complete).
pub const TOTAL_MAX: u64 = 64 * 1024 * 1024;
/// Maximum number of `local_*.json` files read, all folders combined.
pub const FILES_MAX: usize = 512;
/// Maximum length of a title.
pub const TITLE_MAX: usize = 200;

/// A Desktop session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DesktopSession {
    /// Identifier of the transcript in `~/.claude/projects`.
    pub cli_session_id: String,
    pub archived: bool,
    /// Neutralized title, never empty nor shaped like an identifier.
    pub title: Option<String>,
    /// The app made the title up (`titleSource: auto`), as opposed to one the person or the model gave (`user`, `tool`). It is
    /// also how Shelltown's own entries say their title (`desktop_list.rs`).
    pub auto_title: bool,
    /// The entry's own identifier (`sessionId`, `local_<id>`): which entry names the session, the app's own or one Shelltown
    /// wrote. Shelltown's always has one.
    pub entry_id: Option<String>,
}

/// A title that is not one: empty, or an identifier (UUID, or a hexadecimal run of at least eight characters).
fn is_placeholder_title(title: &str) -> bool {
    let t = title.trim();
    t.is_empty()
        || is_strict_uuid(&t.to_ascii_lowercase())
        || (t.len() >= 8 && t.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-'))
}

/// Title ready to be shown: neutralized, secrets masked, `None` if only an identifier remains.
pub fn clean_title(raw: &str) -> Option<String> {
    // Mask before cutting: a secret straddling the limit must not leave a readable prefix.
    let masked = neutralize_line(&mask_secrets(raw).text, TITLE_MAX);
    (!is_placeholder_title(&masked)).then_some(masked)
}

/// The fallback title of a session with no Desktop title: the title it already has if any, otherwise the start of its
/// first message.
pub fn fallback_title(current: Option<&str>, first_prompt: Option<&str>) -> Option<String> {
    current
        .and_then(clean_title)
        .or_else(|| first_prompt.and_then(clean_title))
}

/// Reads a `local_<id>.json`. `None` if it is not an object, or has no strict `cliSessionId`.
pub fn parse_session(bytes: &[u8]) -> Option<DesktopSession> {
    // Real files weigh several hundred KB: we keep only a few fields, the rest is skimmed over.
    #[derive(Deserialize)]
    struct Raw {
        #[serde(rename = "sessionId")]
        entry: Option<Value>,
        #[serde(rename = "cliSessionId")]
        cli: Option<Value>,
        #[serde(rename = "isArchived")]
        archived: Option<Value>,
        title: Option<Value>,
        #[serde(rename = "titleSource")]
        title_source: Option<Value>,
    }
    let raw: Raw = serde_json::from_slice(bytes).ok()?;
    let cli = raw.cli?;
    let cli = cli.as_str().filter(|c| is_strict_uuid(c))?;
    Some(DesktopSession {
        cli_session_id: cli.to_string(),
        archived: raw.archived.and_then(|v| v.as_bool()).unwrap_or(false),
        title: raw
            .title
            .as_ref()
            .and_then(Value::as_str)
            .and_then(clean_title),
        auto_title: raw.title_source.as_ref().and_then(Value::as_str) == Some("auto"),
        entry_id: raw
            .entry
            .as_ref()
            .and_then(Value::as_str)
            .filter(|id| id.len() <= 64)
            .map(str::to_string),
    })
}

/// `archived-sessions.idx`: `{"v":1,"archived":["local_<id>", …]}`. Returns the `local_…` identifiers.
pub fn parse_archived_idx(bytes: &[u8]) -> Option<HashSet<String>> {
    let v: Value = serde_json::from_slice(bytes).ok()?;
    let list = v.get("archived")?.as_array()?;
    Some(
        list.iter()
            .filter_map(Value::as_str)
            .filter(|s| s.len() <= 64)
            .map(str::to_string)
            .collect(),
    )
}

/// What the Desktop index says, at a given moment.
#[derive(Debug, Clone, Default)]
pub struct DesktopIndex {
    by_cli: HashMap<String, DesktopSession>,
    /// At least one `local_*.json` was read: without that, nothing proves we are reading the right format.
    usable: bool,
    /// All the `local_*.json` found were read. Otherwise a session may be wrongly missing: absence proves nothing anymore.
    complete: bool,
    /// `local_*.json` files found, and among them those that could not be read.
    pub files: usize,
    pub unreadable: usize,
}

impl DesktopIndex {
    /// `files`: (file name, content read or `None` if it could not be read). `archived_idx`: content of
    /// `archived-sessions.idx` if it was read.
    pub fn build(files: &[(String, Option<Vec<u8>>)], archived_idx: Option<&[u8]>) -> DesktopIndex {
        let parsed: Vec<_> = files
            .iter()
            .map(|(name, bytes)| (name.clone(), bytes.as_deref().and_then(parse_session)))
            .collect();
        let archived = archived_idx
            .and_then(parse_archived_idx)
            .unwrap_or_default();
        DesktopIndex::from_parsed(&parsed, &archived)
    }

    /// Like `build`, from files already read (the engine does not re-read those that have not changed) and from the
    /// `local_…` identifiers that the `archived-sessions.idx` of all the folders say are archived.
    pub fn from_parsed(
        files: &[(String, Option<DesktopSession>)],
        archived: &HashSet<String>,
    ) -> DesktopIndex {
        let mut index = DesktopIndex::default();
        for (name, parsed) in files {
            let Some(stem) = name
                .strip_prefix("local_")
                .and_then(|n| n.strip_suffix(".json"))
            else {
                continue;
            };
            index.files += 1;
            match parsed {
                Some(s) => {
                    let mut s = s.clone();
                    if archived.contains(&format!("local_{stem}")) {
                        s.archived = true;
                    }
                    index.by_cli.insert(s.cli_session_id.clone(), s);
                }
                None => index.unreadable += 1,
            }
        }
        index.usable = !index.by_cli.is_empty();
        index.complete = index.usable && index.unreadable == 0;
        index
    }

    /// An index that was read, where the absence of a session means "deleted in Desktop".
    pub fn is_complete(&self) -> bool {
        self.complete
    }

    pub fn is_usable(&self) -> bool {
        self.usable
    }

    /// Is there anything to report: `local_*.json` files we could not read?
    pub fn has_problem(&self) -> bool {
        self.unreadable > 0 || (self.files > 0 && !self.usable)
    }

    pub fn get(&self, cli_session_id: &str) -> Option<&DesktopSession> {
        self.by_cli.get(cli_session_id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: &str = "11111111-2222-4333-8444-555555555555";
    const B: &str = "aaaaaaaa-2222-4333-8444-555555555555";

    fn session(cli: &str, archived: bool, title: &str) -> Vec<u8> {
        format!(
            r#"{{"sessionId":"local_x","cliSessionId":"{cli}","isArchived":{archived},"title":"{title}","inconnu":{{"a":1}}}}"#
        )
        .into_bytes()
    }

    #[test]
    fn reads_active_and_archived_and_ignores_unknown_fields() {
        let files = vec![
            (
                format!("local_{A}.json"),
                Some(session(A, false, "Un titre")),
            ),
            (format!("local_{B}.json"), Some(session(B, true, "Autre"))),
        ];
        let i = DesktopIndex::build(&files, None);
        assert!(i.is_complete());
        assert!(!i.get(A).unwrap().archived);
        assert!(i.get(B).unwrap().archived);
        assert_eq!(i.get(A).unwrap().title.as_deref(), Some("Un titre"));
        assert!(i.get(A).is_some() && i.get(B).is_some());
    }

    #[test]
    fn says_whether_the_app_made_the_title_up() {
        let with = |source: &str| {
            parse_session(
                format!(r#"{{"cliSessionId":"{A}","title":"T","titleSource":{source}}}"#)
                    .as_bytes(),
            )
            .unwrap()
            .auto_title
        };
        assert!(with(r#""auto""#));
        assert!(!with(r#""user""#) && !with(r#""tool""#) && !with("null") && !with("1"));
        assert!(!parse_session(&session(A, false, "T")).unwrap().auto_title);
    }

    #[test]
    fn says_which_entry_names_the_session() {
        let s = parse_session(&session(A, false, "T")).unwrap();
        assert_eq!(s.entry_id.as_deref(), Some("local_x"));
        let without = format!(r#"{{"cliSessionId":"{A}","title":"T"}}"#);
        assert_eq!(parse_session(without.as_bytes()).unwrap().entry_id, None);
    }

    #[test]
    fn archived_idx_archives_a_session_even_if_its_file_says_otherwise() {
        let files = vec![(format!("local_{A}.json"), Some(session(A, false, "t")))];
        let idx = format!(r#"{{"v":1,"archived":["local_{A}"]}}"#);
        let i = DesktopIndex::build(&files, Some(idx.as_bytes()));
        assert!(i.get(A).unwrap().archived);
        // An unreadable idx changes nothing.
        let i = DesktopIndex::build(&files, Some(b"pas du json"));
        assert!(!i.get(A).unwrap().archived);
    }

    #[test]
    fn unreadable_format_is_not_usable_and_proves_nothing() {
        let files = vec![
            ("local_zzz.json".to_string(), Some(b"{ casse".to_vec())),
            (
                "local_yyy.json".to_string(),
                Some(br#"{"autre":1}"#.to_vec()),
            ),
            ("deleted_abc".to_string(), Some(b"1762".to_vec())),
        ];
        let i = DesktopIndex::build(&files, None);
        assert!(!i.is_usable());
        assert!(!i.is_complete());
        assert_eq!(i.unreadable, 2);
        assert!(DesktopIndex::build(&[], None).get(A).is_none());
        assert!(!DesktopIndex::build(&[], None).is_usable());
    }

    #[test]
    fn one_unreadable_file_keeps_known_sessions_but_absence_proves_nothing() {
        let files = vec![
            (format!("local_{A}.json"), Some(session(A, false, "t"))),
            ("local_big.json".to_string(), None),
        ];
        let i = DesktopIndex::build(&files, None);
        assert!(i.is_usable());
        assert!(!i.is_complete());
        assert!(i.get(A).is_some());
    }

    #[test]
    fn titles_are_neutralized_and_never_an_identifier() {
        assert_eq!(clean_title("a\tb\nc").as_deref(), Some("a b c"));
        let t = clean_title("x\u{1b}[31my\u{7}z\u{202e}w").unwrap();
        assert!(
            !t.chars().any(|c| c.is_control() || c == '\u{202e}'),
            "{t:?}"
        );
        assert!(clean_title(A).is_none());
        assert!(clean_title("  ").is_none());
        assert!(clean_title("257cca86").is_none());
        assert!(clean_title("New session").is_some());
        let long = "é".repeat(500);
        assert!(clean_title(&long).unwrap().chars().count() <= TITLE_MAX);
        let s = parse_session(&session(A, false, A)).unwrap();
        assert!(s.title.is_none());
    }

    #[test]
    fn secrets_are_masked_before_the_cut() {
        let key = format!("{} sk-ant-api03-{}", "a".repeat(180), "Z".repeat(60));
        let t = clean_title(&key).unwrap();
        assert!(!t.contains("sk-ant-api03"), "{t}");
    }

    #[test]
    fn a_large_file_with_odd_types_is_read_for_its_three_fields() {
        let filler = "x".repeat(600_000);
        let doc = format!(
            r#"{{"toolSurfaceSnapshot":"{filler}","cliSessionId":"{A}","isArchived":"oui","title":42,"autre":[1,{{"a":null}}]}}"#
        );
        let s = parse_session(doc.as_bytes()).unwrap();
        assert!(!s.archived && s.title.is_none());
    }

    #[test]
    fn a_session_without_a_strict_cli_id_is_ignored() {
        assert!(parse_session(br#"{"cliSessionId":"../../etc"}"#).is_none());
        assert!(parse_session(br"[1,2]").is_none());
        assert!(parse_session(br#"{"title":"x"}"#).is_none());
    }
}
