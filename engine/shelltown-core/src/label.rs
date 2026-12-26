//! Texts shown to people.
//!
//! The engine stores codes, never translated text (PROTOCOL.md, section 4). The text is rendered on sending, in the
//! language of the connection: `with_locale` sets that language for the duration of one serialization. Outside `with_locale`, it is
//! a write to the database: the text is not written.
use serde::ser::SerializeMap;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;
use std::cell::Cell;
use std::collections::{BTreeMap, HashMap};
use std::sync::OnceLock;

/// Language of a connection. One more language is added here, in `ALL`, in `locales/` and in the native host.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Locale {
    En,
    Fr,
    It,
    Es,
    De,
    Ja,
    Zh,
    Ko,
}

impl Locale {
    /// All the languages, in the order of `index`.
    pub const ALL: [Locale; 8] = [
        Locale::En,
        Locale::Fr,
        Locale::It,
        Locale::Es,
        Locale::De,
        Locale::Ja,
        Locale::Zh,
        Locale::Ko,
    ];

    /// `fr`, `fr-FR`, `fr_FR.UTF-8`: the base language decides (`zh-Hans`, `zh-TW`: Simplified Chinese, the only one provided).
    /// An unknown language: English.
    pub fn negotiate(wanted: &str) -> Locale {
        let base = wanted
            .split(['-', '_', '.', '@'])
            .next()
            .unwrap_or("")
            .to_ascii_lowercase();
        Locale::ALL
            .into_iter()
            .find(|l| l.as_str() == base)
            .unwrap_or(Locale::En)
    }

    /// Value returned in `welcome.locale`.
    pub fn as_str(self) -> &'static str {
        match self {
            Locale::En => "en",
            Locale::Fr => "fr",
            Locale::It => "it",
            Locale::Es => "es",
            Locale::De => "de",
            Locale::Ja => "ja",
            Locale::Zh => "zh",
            Locale::Ko => "ko",
        }
    }

    /// Rank in `ALL`, for arrays and masks.
    pub fn index(self) -> usize {
        self as usize
    }

    /// Thousands separator: non-breaking space in French, dot in Italian, Spanish and German, comma elsewhere.
    fn thousands(self) -> char {
        match self {
            Locale::Fr => '\u{a0}',
            Locale::It | Locale::Es | Locale::De => '.',
            Locale::En | Locale::Ja | Locale::Zh | Locale::Ko => ',',
        }
    }
}

thread_local! {
    static CURRENT: Cell<Option<Locale>> = const { Cell::new(None) };
    static SEEN: Cell<bool> = const { Cell::new(false) };
}

/// Runs `f` in this language. Also returns true if a language-dependent text was rendered: otherwise, the same
/// frame serves all connections.
pub fn with_locale<R>(locale: Locale, f: impl FnOnce() -> R) -> (R, bool) {
    let previous = CURRENT.with(|c| c.replace(Some(locale)));
    let seen_before = SEEN.with(|s| s.replace(false));
    let result = f();
    let dependent = SEEN.with(|s| s.replace(seen_before));
    CURRENT.with(|c| c.set(previous));
    (result, dependent)
}

fn mark_dependent() {
    SEEN.with(|s| s.set(true));
}

/// True if this code has its text in the catalog (the eight languages have the same codes: a test checks it).
pub fn has_translation(code: &str) -> bool {
    catalog(Locale::En).contains_key(code)
}

/// Text of a code, if it exists. A language without this code falls back to English, never to French.
pub fn text_for(
    code: &str,
    params: Option<&BTreeMap<String, Value>>,
    locale: Locale,
) -> Option<String> {
    let template = |code: &str| {
        catalog(locale)
            .get(code)
            .or_else(|| catalog(Locale::En).get(code))
    };
    if code == "notice.compact_boundary" {
        let number = |key: &str| params.and_then(|p| p.get(key)).and_then(Value::as_u64);
        let variant = match (number("pre"), number("post")) {
            (Some(_), Some(_)) => "notice.compact_boundary.both",
            (Some(_), None) => "notice.compact_boundary.pre",
            _ => code,
        };
        return template(variant).map(|t| fill(t, params, locale));
    }
    template(code).map(|t| fill(t, params, locale))
}

/// `6107` becomes `6 107` in French, `6,107` in English, `6.107` in German.
fn group(n: u64, locale: Locale) -> String {
    let digits = n.to_string();
    let separator = locale.thousands();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(separator);
        }
        out.push(c);
    }
    out
}

/// Replaces `{key}` with the parameter's value. A missing parameter leaves the marker: never a panic.
fn fill(template: &str, params: Option<&BTreeMap<String, Value>>, locale: Locale) -> String {
    let Some(params) = params else {
        return template.to_string();
    };
    let mut out = template.to_string();
    for (key, value) in params {
        let marker = format!("{{{key}}}");
        if !out.contains(&marker) {
            continue;
        }
        let rendered = match value {
            Value::Number(n) => n
                .as_u64()
                .map_or_else(|| n.to_string(), |v| group(v, locale)),
            Value::String(s) => s.clone(),
            other => other.to_string(),
        };
        out = out.replace(&marker, &rendered);
    }
    out
}

/// Interface text. `code` is stable, `text` is rendered on sending.
#[derive(Debug, Clone, PartialEq)]
pub struct Label {
    pub code: String,
    /// Text received as is: only useful for a code without a translation.
    pub text: Option<String>,
    pub params: Option<BTreeMap<String, Value>>,
}

impl Label {
    pub fn new(code: &str) -> Label {
        Label {
            code: code.to_string(),
            text: None,
            params: None,
        }
    }

    pub fn with_params(code: &str, params: &[(&str, Value)]) -> Label {
        let map = params
            .iter()
            .map(|(k, v)| ((*k).to_string(), v.clone()))
            .collect();
        Label {
            code: code.to_string(),
            text: None,
            params: Some(map),
        }
    }
}

impl Serialize for Label {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let locale = CURRENT.with(Cell::get);
        let mut map = serializer.serialize_map(None)?;
        map.serialize_entry("code", &self.code)?;
        if let Some(locale) = locale {
            mark_dependent();
            let text = text_for(&self.code, self.params.as_ref(), locale)
                .or_else(|| self.text.clone())
                .unwrap_or_else(|| self.code.clone());
            map.serialize_entry("text", &text)?;
        } else if let Some(text) = &self.text {
            // A code unknown to this build keeps its original text.
            if !has_translation(&self.code) {
                map.serialize_entry("text", text)?;
            }
        }
        if let Some(params) = &self.params {
            map.serialize_entry("params", params)?;
        }
        map.end()
    }
}

impl<'de> Deserialize<'de> for Label {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        struct Raw {
            code: String,
            #[serde(default)]
            text: Option<String>,
            #[serde(default)]
            params: Option<BTreeMap<String, Value>>,
        }
        let raw = Raw::deserialize(deserializer)?;
        Ok(Label {
            code: raw.code,
            text: raw.text,
            params: raw.params,
        })
    }
}

/// Plain string in the protocol, but language-dependent when it is a known label: `@tool.Bash`,
/// `@room.pause`. Everything else passes as is, including a project name chosen by a person.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LocalText(pub String);

impl LocalText {
    /// Label of the tool `name`.
    pub fn tool(name: &str) -> LocalText {
        LocalText(format!("@tool.{name}"))
    }

    /// Catalog text.
    pub fn code(code: &str) -> LocalText {
        LocalText(format!("@{code}"))
    }

    /// Catalog text with parameters (`{key}`), kept in the string: `@code?key=value&key=value`. The values
    /// keep no `&`, `=`, `?` or `@`.
    pub fn code_with(code: &str, params: &[(&str, &str)]) -> LocalText {
        let clean = |v: &str| v.replace(['&', '=', '?'], " ");
        let pairs: Vec<String> = params
            .iter()
            .map(|(k, v)| format!("{k}={}", clean(v)))
            .collect();
        LocalText(format!("@{code}?{}", pairs.join("&")))
    }

    pub fn raw(text: impl Into<String>) -> LocalText {
        LocalText(text.into())
    }

    /// Text to show in this language.
    pub fn render(&self, locale: Locale) -> String {
        if let Some(name) = self.0.strip_prefix("@tool.") {
            return tool_label(name, locale);
        }
        if let Some(rest) = self.0.strip_prefix('@') {
            let (code, query) = rest.split_once('?').unwrap_or((rest, ""));
            let params: BTreeMap<String, Value> = query
                .split('&')
                .filter_map(|pair| pair.split_once('='))
                .map(|(k, v)| (k.to_string(), Value::String(v.to_string())))
                .collect();
            if let Some(text) = text_for(code, (!params.is_empty()).then_some(&params), locale) {
                return text;
            }
        }
        self.0.clone()
    }
}

impl Serialize for LocalText {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match CURRENT.with(Cell::get) {
            Some(locale) => {
                if self.0.starts_with('@') {
                    mark_dependent();
                }
                serializer.serialize_str(&self.render(locale))
            }
            None => serializer.serialize_str(&self.0),
        }
    }
}

impl<'de> Deserialize<'de> for LocalText {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        String::deserialize(deserializer).map(LocalText)
    }
}

/// Readable label of a tool. An unknown name stays its own label: it comes from a hostile source, the caller has
/// already neutralized it.
pub fn tool_label(name: &str, locale: Locale) -> String {
    let known = |key: &str| {
        let code = format!("tool.label.{key}");
        catalog(locale)
            .get(&code)
            .or_else(|| catalog(Locale::En).get(&code))
            .cloned()
            .unwrap_or_else(|| name.to_string())
    };
    match name {
        "Bash" => known("terminal"),
        "Read" => known("file_read"),
        "Edit" | "MultiEdit" => known("file_edit"),
        "Write" => known("file_write"),
        "Glob" | "Grep" | "LS" => known("file_search"),
        "WebSearch" => known("web_search"),
        "WebFetch" => known("web_fetch"),
        "Agent" | "Task" => known("subagent"),
        "TodoWrite" | "TaskCreate" | "TaskUpdate" => known("todo"),
        "ExitPlanMode" | "EnterPlanMode" => known("plan"),
        "AskUserQuestion" => known("question"),
        "NotebookEdit" | "NotebookRead" => known("notebook"),
        "Skill" => known("skill"),
        "SendMessage" => known("message"),
        "EnterWorktree" | "ExitWorktree" => known("worktree"),
        "CronCreate" | "CronDelete" | "CronList" | "ScheduleWakeup" => known("schedule"),
        other => match other.strip_prefix("mcp__") {
            Some(rest) => match rest.split_once("__") {
                Some((server, tool)) => format!("{server} · {tool}"),
                None => rest.to_string(),
            },
            None => other.to_string(),
        },
    }
}

/// Texts of a language: `locales/<language>.json`, a flat object code → text, read once.
type Table = HashMap<String, String>;

fn catalog(locale: Locale) -> &'static Table {
    static TABLES: OnceLock<Vec<Table>> = OnceLock::new();
    &TABLES.get_or_init(|| {
        let sources: [&str; 8] = [
            include_str!("../locales/en.json"),
            include_str!("../locales/fr.json"),
            include_str!("../locales/it.json"),
            include_str!("../locales/es.json"),
            include_str!("../locales/de.json"),
            include_str!("../locales/ja.json"),
            include_str!("../locales/zh.json"),
            include_str!("../locales/ko.json"),
        ];
        sources
            .iter()
            .map(|s| serde_json::from_str(s).expect("readable language catalog"))
            .collect()
    })[locale.index()]
}

/// Test helper: in every language, a text Shelltown pastes into a CLI begins with a letter (a leading `#`, `/`, `!`, `@` or `$`
/// means something to the CLI). `build` composes it with the catalog's sentences.
#[cfg(test)]
pub(crate) fn each_language_begins_with_a_letter(
    build: impl Fn(&dyn Fn(&str, &[(&str, &str)]) -> String) -> String,
) {
    for locale in Locale::ALL {
        let say = |code: &str, params: &[(&str, &str)]| {
            let map: BTreeMap<String, Value> = params
                .iter()
                .map(|(k, v)| ((*k).to_string(), Value::String((*v).to_string())))
                .collect();
            text_for(code, (!map.is_empty()).then_some(&map), locale).unwrap()
        };
        let text = build(&say);
        assert!(
            text.chars().next().is_some_and(char::is_alphabetic),
            "{locale:?}: {text:?}"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn placeholders(text: &str) -> Vec<String> {
        let mut found: Vec<String> = text
            .split('{')
            .skip(1)
            .filter_map(|p| p.split_once('}').map(|(name, _)| name.to_string()))
            .collect();
        found.sort();
        found.dedup();
        found
    }

    #[test]
    fn every_language_has_every_code_and_the_same_parameters() {
        let en = catalog(Locale::En);
        for locale in Locale::ALL {
            let table = catalog(locale);
            let mut missing: Vec<&String> = en.keys().filter(|k| !table.contains_key(*k)).collect();
            missing.sort();
            assert!(
                missing.is_empty(),
                "{}: missing codes {missing:?}",
                locale.as_str()
            );
            let mut extra: Vec<&String> = table.keys().filter(|k| !en.contains_key(*k)).collect();
            extra.sort();
            assert!(
                extra.is_empty(),
                "{}: unknown codes {extra:?}",
                locale.as_str()
            );
            for (code, text) in table {
                assert!(
                    !text.trim().is_empty(),
                    "{}: {code} is empty",
                    locale.as_str()
                );
                assert_eq!(
                    placeholders(text),
                    placeholders(&en[code]),
                    "{}: parameters of {code}",
                    locale.as_str()
                );
            }
        }
    }

    /// Languages whose text is written (the others fall back to a copy of English for the duration of a translation batch).
    const TRANSLATED: &[Locale] = &[
        Locale::Fr,
        Locale::It,
        Locale::Es,
        Locale::De,
        Locale::Ja,
        Locale::Zh,
        Locale::Ko,
    ];

    #[test]
    fn a_language_is_translated_not_copied_from_english() {
        let en = catalog(Locale::En);
        for locale in TRANSLATED.iter().copied() {
            let table = catalog(locale);
            let same = en.iter().filter(|(k, v)| table.get(*k) == Some(*v)).count();
            assert!(
                (same as f64) / (en.len() as f64) < 0.35,
                "{}: too many texts identical to English ({same}/{})",
                locale.as_str(),
                en.len()
            );
        }
    }

    #[test]
    fn negotiation_follows_the_base_language() {
        assert_eq!(Locale::negotiate("fr-FR"), Locale::Fr);
        assert_eq!(Locale::negotiate("zh-Hans"), Locale::Zh);
        assert_eq!(Locale::negotiate("DE_de"), Locale::De);
        assert_eq!(Locale::negotiate("ja_JP.UTF-8"), Locale::Ja);
        assert_eq!(Locale::negotiate("pt-BR"), Locale::En);
        assert_eq!(Locale::negotiate(""), Locale::En);
        for l in Locale::ALL {
            assert_eq!(Locale::negotiate(l.as_str()), l);
            assert_eq!(Locale::ALL[l.index()], l);
        }
    }

    #[test]
    fn local_text_carries_its_parameters() {
        let text = LocalText::code_with("meeting.waiting_terminal", &[("name", "Ada")]);
        assert_eq!(
            text.render(Locale::En),
            "Waiting for an answer in Ada's terminal"
        );
        assert_eq!(
            text.render(Locale::Fr),
            "En attente d'une réponse dans le terminal de Ada"
        );
        // A value cannot add a parameter.
        let tricky = LocalText::code_with("gx.scan.git_hook", &[("name", "1&code=x?y")]);
        assert_eq!(
            tricky.render(Locale::En),
            ".git/hooks/1 code x y: git script"
        );
        // An ordinary string, even with a `?`, passes as is.
        assert_eq!(LocalText::raw("quoi ?").render(Locale::En), "quoi ?");
    }

    #[test]
    fn numbers_are_grouped_per_language() {
        let params: BTreeMap<String, Value> = [
            ("pre".to_string(), Value::from(6107)),
            ("post".to_string(), Value::from(1200)),
        ]
        .into();
        assert!(
            text_for("notice.compact_boundary", Some(&params), Locale::En)
                .unwrap()
                .contains("6,107")
        );
        assert!(
            text_for("notice.compact_boundary", Some(&params), Locale::De)
                .unwrap()
                .contains("6.107")
        );
    }
}
