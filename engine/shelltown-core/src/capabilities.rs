//! Capabilities (issue #41): pure parsing of what declares a skill, a command, an MCP server or a plugin. No disk, no process.
//!
//! Everything here comes from a file the engine did not write, possibly from a repository that is not approved: it is hostile.
//! This module bounds it, neutralizes it and, above all, **never keeps a secret**: an MCP server is reduced to the NAMES of its
//! environment variables and headers; their values are never copied out of the text that was parsed. An address is cut to scheme
//! and host, a program to its file name.
use crate::fingerprint::sha256_hex;
use crate::memory::{clean_line, frontmatter_fields};
use serde_json::Value;

/// Items in one answer.
pub const MAX_ITEMS: usize = 600;
/// Environment variable and header names kept per MCP server.
pub const MAX_NAMES: usize = 40;
/// MCP servers read from one file.
pub const MAX_SERVERS: usize = 200;
/// Top-level names of a Codex `config.toml` kept for a review (Codex 0.167 knows about a hundred).
const MAX_KEYS: usize = 256;
/// Bytes read from the head of a `SKILL.md` or a command: the header is all that is needed.
pub const MAX_HEAD_BYTES: usize = 8 * 1024;
/// A one-line description.
pub const MAX_DESCRIPTION: usize = 400;
const MAX_NAME: usize = 120;

/// Stable identifier: a digest of what makes a capability itself, never a readable path.
pub fn capability_id(parts: &[&str]) -> String {
    let h = sha256_hex(parts.join("\n").as_bytes());
    format!("cap_{}", &h[..16])
}

/// A capability name as shown: cleaned and bounded.
pub fn clean_name(raw: &str) -> String {
    clean_line(raw, MAX_NAME)
}

// --- Markdown files with a header (skills, commands) ---------------------------------------------------------------

/// The fields of a skill or command header that Shelltown shows. Raw: the caller neutralizes what it displays.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Header {
    pub name: Option<String>,
    pub description: Option<String>,
}

/// Reads the YAML header of a skill or a command (the same parser as the memories) and, when it has no description, the first
/// line of the text. Never fails: a file without a header gives an empty `Header` (the folder or file name is then the name).
pub fn parse_header(text: &str) -> Header {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    if let Some(f) = frontmatter_fields(text) {
        let first = first_text_line(&f.body);
        return Header {
            name: f.name.filter(|n| !n.trim().is_empty()),
            description: f.description.filter(|d| !d.trim().is_empty()).or(first),
        };
    }
    // A header that does not parse (cut, oversized) is no description: only a file with no header gives its first line.
    let description = if text.starts_with("---") {
        None
    } else {
        first_text_line(text)
    };
    Header {
        name: None,
        description,
    }
}

fn first_text_line(text: &str) -> Option<String> {
    text.lines()
        .map(|l| l.trim().trim_start_matches('#').trim())
        .find(|l| !l.is_empty() && !l.starts_with("---"))
        .map(str::to_string)
}

// --- MCP servers ------------------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Transport {
    Stdio,
    Http,
    Sse,
    Unknown,
}

/// An MCP server as declared. Holds no secret: names only.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct McpDecl {
    pub name: String,
    pub transport: Transport,
    pub target: Option<String>,
    pub env_names: Vec<String>,
    pub header_names: Vec<String>,
    pub disabled: bool,
}

/// Scheme and host (and port) of an address: no credentials, path, query or fragment. `None` for anything unusual.
pub fn redact_url(url: &str) -> Option<String> {
    let url = url.trim();
    let (scheme, rest) = url.split_once("://")?;
    if !matches!(
        scheme.to_ascii_lowercase().as_str(),
        "http" | "https" | "ws" | "wss"
    ) {
        return None;
    }
    let authority = rest.split(['/', '?', '#']).next()?;
    // Credentials are dropped, never shown.
    let host = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
    if host.is_empty()
        || host.len() > 150
        || !host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | ':' | '[' | ']'))
    {
        return None;
    }
    Some(format!("{}://{}", scheme.to_ascii_lowercase(), host))
}

/// File name of a program: its folders (which may hold a user name) are not shown, its arguments are never read, and a leading
/// `KEY=value` word (an environment assignment, which may hold a secret) is dropped. A path may contain spaces, so it is never
/// split on them: only a space followed by `-` (a flag) ends it.
pub fn program_name(command: &str) -> Option<String> {
    let mut rest = command.trim();
    // `KEY=value program`: drop the assignment words.
    while let Some((word, tail)) = rest.split_once(char::is_whitespace) {
        let is_assignment = word.split_once('=').is_some_and(|(k, _)| {
            !k.is_empty()
                && !k.starts_with(|c: char| c.is_ascii_digit())
                && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        });
        if !is_assignment {
            break;
        }
        rest = tail.trim_start();
    }
    let path_like = rest.starts_with(['/', '~', '.']);
    // What is left is itself an assignment (`FOO=/a/b/srv`): no program.
    if !path_like
        && rest
            .split_whitespace()
            .next()
            .is_some_and(|w| w.contains('='))
    {
        return None;
    }
    let program = if path_like {
        rest.find(" -").map_or(rest, |i| &rest[..i])
    } else {
        rest.split_whitespace().next().unwrap_or("")
    };
    let name = clean_line(
        program
            .trim_end_matches('/')
            .rsplit('/')
            .next()
            .unwrap_or(""),
        80,
    );
    // A word that is itself an assignment (`KEY=value` alone) is not a program.
    (!name.is_empty() && !name.contains('=')).then_some(name)
}

fn push_name(into: &mut Vec<String>, raw: &str) {
    let n = clean_line(raw, 80);
    if !n.is_empty() && into.len() < MAX_NAMES && !into.contains(&n) {
        into.push(n);
    }
}

/// The `mcpServers` object of `.claude.json`, `.mcp.json` or a plugin: `{ "name": { ... } }`. Values of `env` and `headers` are
/// never read, only their keys.
pub fn mcp_from_json(servers: &Value) -> Vec<McpDecl> {
    let Some(map) = servers.as_object() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (name, cfg) in map.iter().take(MAX_SERVERS) {
        let name = clean_name(name);
        if name.is_empty() {
            continue;
        }
        let command = cfg.get("command").and_then(Value::as_str);
        let url = cfg.get("url").and_then(Value::as_str);
        let transport = match cfg.get("type").and_then(Value::as_str) {
            Some("stdio") => Transport::Stdio,
            Some("http") => Transport::Http,
            Some("sse") => Transport::Sse,
            Some(_) => Transport::Unknown,
            None if command.is_some() => Transport::Stdio,
            None if url.is_some() => Transport::Http,
            None => Transport::Unknown,
        };
        let target = match transport {
            Transport::Stdio => command.and_then(program_name),
            _ => url.and_then(redact_url),
        };
        let mut env_names = Vec::new();
        if let Some(env) = cfg.get("env").and_then(Value::as_object) {
            for k in env.keys() {
                push_name(&mut env_names, k);
            }
        }
        let mut header_names = Vec::new();
        if let Some(h) = cfg.get("headers").and_then(Value::as_object) {
            for k in h.keys() {
                push_name(&mut header_names, k);
            }
        }
        let disabled = cfg.get("disabled").and_then(Value::as_bool) == Some(true)
            || cfg.get("enabled").and_then(Value::as_bool) == Some(false);
        out.push(McpDecl {
            name,
            transport,
            target,
            env_names,
            header_names,
            disabled,
        });
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

// --- Codex configuration (TOML) ---------------------------------------------------------------------------------------

/// What Shelltown reads of `config.toml` (user or project) of Codex.
#[derive(Debug, Default, Clone)]
pub struct CodexConfig {
    pub mcp: Vec<McpDecl>,
    /// `[plugins."name@marketplace"]`: id and `enabled`.
    pub plugins: Vec<(String, bool)>,
    /// `[projects."<folder>"]`: folder and `trust_level`.
    pub trust: Vec<(String, String)>,
    /// The top-level keys and tables the file sets, each once, in order: names only, never a value.
    pub keys: Vec<String>,
    /// Each server of `mcp` in the file's order, with what it starts for a review: its `command` as written, or its address
    /// (`redact_url`).
    pub launch: Vec<(String, Option<String>)>,
    /// Something was left unread (past the bounds on lines, servers, names or a value's length): what a review shows of the
    /// file is not all of it.
    pub partial: bool,
    /// The top-level `model` and `model_reasoning_effort`: what Codex runs when none is passed. Bounded, unchecked: the caller
    /// keeps only a model and an effort Codex lists.
    pub model: Option<String>,
    pub effort: Option<String>,
}

fn push_key(out: &mut CodexConfig, raw: &str) {
    let key = clean_line(raw, 80);
    if key.is_empty() || out.keys.contains(&key) {
        return;
    }
    if out.keys.len() >= MAX_KEYS {
        out.partial = true;
    } else {
        out.keys.push(key);
    }
}

/// Splits `a.b."c.d"` into its segments. `None` when it is not a plain key path.
fn key_path(s: &str) -> Option<Vec<String>> {
    let mut out = Vec::new();
    let mut chars = s.trim().chars().peekable();
    loop {
        while chars.peek() == Some(&' ') {
            chars.next();
        }
        let mut seg = String::new();
        match chars.peek() {
            Some('"') => {
                chars.next();
                loop {
                    match chars.next()? {
                        '"' => break,
                        '\\' => seg.push(chars.next()?),
                        c => seg.push(c),
                    }
                }
            }
            Some('\'') => {
                chars.next();
                loop {
                    match chars.next()? {
                        '\'' => break,
                        c => seg.push(c),
                    }
                }
            }
            Some(_) => {
                while let Some(&c) = chars.peek() {
                    if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                        seg.push(c);
                        chars.next();
                    } else {
                        break;
                    }
                }
                if seg.is_empty() {
                    return None;
                }
            }
            None => return None,
        }
        out.push(seg);
        while chars.peek() == Some(&' ') {
            chars.next();
        }
        match chars.next() {
            None => return Some(out),
            Some('.') => {}
            Some(_) => return None,
        }
    }
}

/// Where `target` first appears outside a string of the line.
fn outside_quotes(line: &str, target: char) -> Option<usize> {
    let mut quote: Option<char> = None;
    let mut escaped = false;
    for (i, c) in line.char_indices() {
        match quote {
            Some(q) => {
                if escaped {
                    escaped = false;
                } else if c == '\\' && q == '"' {
                    escaped = true;
                } else if c == q {
                    quote = None;
                }
            }
            None if c == '"' || c == '\'' => quote = Some(c),
            None if c == target => return Some(i),
            None => {}
        }
    }
    None
}

/// Removes a `# comment` that is not inside a string.
fn strip_comment(line: &str) -> &str {
    outside_quotes(line, '#').map_or(line, |i| &line[..i])
}

/// Bracket depth left open by a value, and whether a multi-line string is left open.
fn open_state(value: &str, mut depth: i32, mut triple: Option<char>) -> (i32, Option<char>) {
    let b: Vec<char> = value.chars().collect();
    let mut i = 0;
    let mut quote: Option<char> = None;
    let mut escaped = false;
    while i < b.len() {
        let c = b[i];
        if let Some(q) = triple {
            if c == q && b.get(i + 1) == Some(&q) && b.get(i + 2) == Some(&q) {
                triple = None;
                i += 2;
            }
        } else if let Some(q) = quote {
            if escaped {
                escaped = false;
            } else if c == '\\' && q == '"' {
                escaped = true;
            } else if c == q {
                quote = None;
            }
        } else {
            match c {
                '"' | '\'' => {
                    if b.get(i + 1) == Some(&c) && b.get(i + 2) == Some(&c) {
                        triple = Some(c);
                        i += 2;
                    } else {
                        quote = Some(c);
                    }
                }
                '#' => break,
                '[' | '{' => depth += 1,
                ']' | '}' => depth -= 1,
                _ => {}
            }
        }
        i += 1;
    }
    (depth, triple)
}

fn toml_string(v: &str) -> Option<String> {
    let v = v.trim();
    let inner = |q: char| v.strip_prefix(q).and_then(|r| r.strip_suffix(q));
    if let Some(lit) = inner('\'') {
        return Some(lit.to_string());
    }
    let basic = inner('"')?;
    let mut out = String::with_capacity(basic.len());
    let mut chars = basic.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('"') => out.push('"'),
            Some('\\') => out.push('\\'),
            Some(other) => {
                out.push('\\');
                out.push(other);
            }
            None => out.push('\\'),
        }
    }
    Some(out)
}

/// Keys of an inline table `{ A = "x", B = "y" }`: names only, values skipped.
fn inline_keys(v: &str) -> Vec<String> {
    let v = v.trim();
    let Some(inner) = v
        .strip_prefix('{')
        .and_then(|s| s.rsplit_once('}'))
        .map(|(a, _)| a)
    else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let (mut depth, mut quote, mut escaped, mut at_key) = (0i32, None::<char>, false, true);
    let mut current = String::new();
    for c in inner.chars() {
        if let Some(q) = quote {
            if at_key {
                current.push(c);
            }
            if escaped {
                escaped = false;
            } else if c == '\\' && q == '"' {
                escaped = true;
            } else if c == q {
                quote = None;
            }
            continue;
        }
        match c {
            '"' | '\'' => {
                quote = Some(c);
                if at_key {
                    current.push(c);
                }
            }
            '{' | '[' => depth += 1,
            '}' | ']' => depth -= 1,
            '=' if depth == 0 && at_key => {
                if let Some(p) = key_path(&current) {
                    if p.len() == 1 {
                        out.push(p[0].clone());
                    }
                }
                at_key = false;
            }
            ',' if depth == 0 => {
                current.clear();
                at_key = true;
            }
            c if at_key => current.push(c),
            _ => {}
        }
    }
    out
}

/// Reads `[mcp_servers.*]`, `[plugins.*]` and `[projects.*]` of a Codex `config.toml`. A line scanner, not a full TOML parser:
/// it knows tables, keys, strings, booleans and inline tables, skips multi-line values, and keeps only the NAMES of environment
/// variables and headers. A token written in the file never leaves it.
pub fn parse_codex_config(text: &str) -> CodexConfig {
    #[derive(Default)]
    struct Server {
        command: Option<String>,
        url: Option<String>,
        enabled: Option<bool>,
        env: Vec<String>,
        headers: Vec<String>,
    }
    let mut servers: Vec<(String, Server)> = Vec::new();
    let mut out = CodexConfig::default();
    let mut table: Vec<String> = Vec::new();
    let mut lines = text.lines().map(strip_comment).peekable();
    let mut count = 0usize;
    while let Some(raw) = lines.next() {
        count += 1;
        if count > 20_000 {
            out.partial = true;
            break;
        }
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        if let Some(rest) = line.strip_prefix('[') {
            // `[[array of tables]]` is of no use here, but for its name.
            if let Some(inner) = rest.strip_prefix('[') {
                if let Some(path) = inner.strip_suffix("]]").and_then(key_path) {
                    push_key(&mut out, &path[0]);
                }
                table = vec!["!".into()];
                continue;
            }
            table = rest
                .strip_suffix(']')
                .and_then(key_path)
                .unwrap_or_else(|| vec!["!".into()]);
            if table[0] != "!" {
                push_key(&mut out, &table[0]);
            }
            continue;
        }
        // The first `=` outside a quoted key (`a."b=c" = 1`).
        let Some((key, first)) = outside_quotes(line, '=').map(|i| (&line[..i], &line[i + 1..]))
        else {
            continue;
        };
        // A value that spans lines: gather it, so that a line inside it is never read as a key or a table.
        let mut value = first.trim().to_string();
        let (mut depth, mut triple) = open_state(&value, 0, None);
        let mut extra = 0;
        while (depth > 0 || triple.is_some()) && extra < 400 {
            let Some(next) = lines.next() else { break };
            extra += 1;
            if value.len() < 4096 {
                value.push(' ');
                value.push_str(next.trim());
            }
            (depth, triple) = open_state(next, depth, triple);
        }
        // Still open past the bound: the lines after it could be read as keys of their own.
        out.partial |= depth > 0 || triple.is_some();
        let Some(key) = key_path(key) else { continue };
        let mut full: Vec<String> = table.clone();
        full.extend(key);
        if full.first().map(String::as_str) == Some("!") {
            continue;
        }
        push_key(&mut out, &full[0]);
        match full
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>()
            .as_slice()
        {
            ["mcp_servers", name, rest @ ..] => {
                let idx = match servers.iter().position(|(n, _)| n == name) {
                    Some(i) => i,
                    None => {
                        if servers.len() >= MAX_SERVERS {
                            out.partial = true;
                            continue;
                        }
                        servers.push(((*name).to_string(), Server::default()));
                        servers.len() - 1
                    }
                };
                let s = &mut servers[idx].1;
                match rest {
                    ["command"] => s.command = toml_string(&value),
                    ["url"] => s.url = toml_string(&value),
                    ["enabled"] => {
                        s.enabled = matches!(value.trim(), "true" | "false")
                            .then_some(value.trim() == "true");
                    }
                    ["bearer_token_env_var"] => {
                        if let Some(v) = toml_string(&value) {
                            push_name(&mut s.headers, &v);
                        }
                    }
                    ["env"] => inline_keys(&value)
                        .iter()
                        .for_each(|k| push_name(&mut s.env, k)),
                    ["http_headers" | "env_http_headers"] => inline_keys(&value)
                        .iter()
                        .for_each(|k| push_name(&mut s.headers, k)),
                    ["env", var] => push_name(&mut s.env, var),
                    ["http_headers" | "env_http_headers", h] => push_name(&mut s.headers, h),
                    _ => {}
                }
            }
            ["plugins", id, "enabled"] => {
                if matches!(value.trim(), "true" | "false") {
                    out.plugins
                        .push(((*id).to_string(), value.trim() == "true"));
                }
            }
            ["projects", folder, "trust_level"] => {
                if let Some(level) = toml_string(&value) {
                    out.trust.push(((*folder).to_string(), level));
                }
            }
            ["model"] => out.model = toml_string(&value).filter(|v| v.len() <= 120),
            ["model_reasoning_effort"] => {
                out.effort = toml_string(&value).filter(|v| v.len() <= 40);
            }
            _ => {}
        }
    }
    for (name, s) in servers {
        let name = clean_name(&name);
        if name.is_empty() {
            continue;
        }
        let what = s
            .command
            .clone()
            .or_else(|| s.url.as_deref().and_then(redact_url));
        out.launch.push((name.clone(), what));
        let (transport, target) = match (&s.command, &s.url) {
            (Some(c), _) => (Transport::Stdio, program_name(c)),
            (None, Some(u)) => (Transport::Http, redact_url(u)),
            _ => (Transport::Unknown, None),
        };
        out.mcp.push(McpDecl {
            name,
            transport,
            target,
            env_names: s.env,
            header_names: s.headers,
            disabled: s.enabled == Some(false),
        });
    }
    out.mcp.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn header_fields_are_read_and_cleaned() {
        let h = parse_header("---\nname: ads\ndescription: \"When the user wants ads.\"\nmetadata:\n  version: 2\n---\n# Body\n");
        assert_eq!(h.name.as_deref(), Some("ads"));
        assert_eq!(h.description.as_deref(), Some("When the user wants ads."));
        let folded =
            parse_header("---\ndescription: >\n  first part\n  second part\nname: x\n---\n");
        assert_eq!(
            folded.description.as_deref(),
            Some("first part second part")
        );
        // Plain value continued on the next line.
        let plain = parse_header("---\ndescription: one two\n  three\n---\n");
        assert_eq!(plain.description.as_deref(), Some("one two three"));
        // Nested keys are not top-level fields.
        let nested = parse_header("---\nmetadata:\n  name: inner\n---\n");
        assert_eq!(nested.name, None);
    }

    #[test]
    fn a_command_without_header_uses_its_first_line() {
        let h = parse_header("\n# Review the diff\n\nRead the staged changes.\n");
        assert_eq!(h.name, None);
        assert_eq!(h.description.as_deref(), Some("Review the diff"));
        assert_eq!(parse_header("").description, None);
    }

    #[test]
    fn the_header_is_raw_and_an_unparsable_one_gives_no_description() {
        // Cleaning is the caller's job (one constructor in the engine): the parser hands over what the file said.
        let h = parse_header("---\nname: \"a\u{202e}b\"\ndescription: \"token sk-ant-api03-abcdefghijklmnopqrstuvwx\"\n---\n");
        assert!(h.name.unwrap().contains('\u{202e}'));
        assert!(h.description.unwrap().contains("sk-ant-api03"));
        // Unterminated or oversized header: no description (not the header's own lines).
        assert_eq!(
            parse_header("---\nname: x\ndescription: y\n").description,
            None
        );
        let big = format!("---\ndescription: {}\n---\n", "x".repeat(5000));
        assert_eq!(parse_header(&big).description, None);
    }

    #[test]
    fn urls_are_cut_to_scheme_and_host() {
        assert_eq!(
            redact_url("https://user:pw@api.example.com:8443/mcp?token=abc#x").as_deref(),
            Some("https://api.example.com:8443")
        );
        assert_eq!(
            redact_url("HTTP://localhost/sse").as_deref(),
            Some("http://localhost")
        );
        assert_eq!(redact_url("file:///etc/passwd"), None);
        assert_eq!(redact_url("javascript://x"), None);
        assert_eq!(redact_url("https://exa mple.com"), None);
        assert_eq!(redact_url("https://"), None);
        assert_eq!(
            program_name("/Users/ada/.local/bin/my-server --token abc").as_deref(),
            Some("my-server")
        );
        assert_eq!(program_name("npx").as_deref(), Some("npx"));
        // A path with spaces is not split; a flag ends it; an environment assignment is never shown.
        assert_eq!(
            program_name("/Users/John Doe/bin/my server").as_deref(),
            Some("my server")
        );
        assert_eq!(
            program_name("/opt/x y/srv -v --key a/b").as_deref(),
            Some("srv")
        );
        assert_eq!(
            program_name("API_KEY=SECRETVAL npx -y pkg").as_deref(),
            Some("npx")
        );
        assert_eq!(program_name("A=1 B=2 /opt/bin/srv").as_deref(), Some("srv"));
        assert_eq!(program_name("API_KEY=SECRETVAL"), None);
        assert_eq!(program_name("FOO=/a/b/srv"), None);
        assert_eq!(program_name("  "), None);
    }

    #[test]
    fn mcp_servers_keep_names_never_values() {
        let v: Value = serde_json::from_str(
            r#"{"tracker":{"type":"http","url":"https://u:p@tracker.example.com/mcp?k=SECRETQ","headers":{"Authorization":"Bearer SECRETH"}},
                "local":{"command":"/opt/bin/srv","args":["--key","SECRETA"],"env":{"API_KEY":"SECRETV","REGION":"eu"}},
                "off":{"command":"x","disabled":true}}"#,
        )
        .unwrap();
        let servers = mcp_from_json(&v);
        let dump = format!("{servers:?}");
        for secret in ["SECRETQ", "SECRETH", "SECRETA", "SECRETV", "u:p"] {
            assert!(!dump.contains(secret), "{secret} leaked: {dump}");
        }
        let local = servers.iter().find(|s| s.name == "local").unwrap();
        assert_eq!(local.transport, Transport::Stdio);
        assert_eq!(local.target.as_deref(), Some("srv"));
        assert_eq!(local.env_names, vec!["API_KEY", "REGION"]);
        let tracker = servers.iter().find(|s| s.name == "tracker").unwrap();
        assert_eq!(
            tracker.target.as_deref(),
            Some("https://tracker.example.com")
        );
        assert_eq!(tracker.header_names, vec!["Authorization"]);
        assert!(servers.iter().find(|s| s.name == "off").unwrap().disabled);
        assert!(mcp_from_json(&Value::Null).is_empty());
    }

    #[test]
    fn too_many_names_are_bounded() {
        let env: String = (0..100)
            .map(|i| format!("\"V{i}\":\"x\""))
            .collect::<Vec<_>>()
            .join(",");
        let v: Value = serde_json::from_str(&format!(
            "{{\"s\":{{\"command\":\"c\",\"env\":{{{env}}}}}}}"
        ))
        .unwrap();
        assert_eq!(mcp_from_json(&v)[0].env_names.len(), MAX_NAMES);
    }

    #[test]
    fn codex_config_is_scanned_without_keeping_secrets() {
        let text = r#"
model = "gpt"
[mcp_servers.node_repl]
command = "/opt/homebrew/bin/node"
args = [
  "[mcp_servers.fake]",
  "--token=SECRETARG",
]
enabled = true
[mcp_servers.node_repl.env]
NODE_TOKEN = "SECRETENV"
OTHER = 'x'
[mcp_servers."docs.site"]
url = "https://docs.example.com/mcp?key=SECRETURL" # trailing comment
bearer_token_env_var = "DOCS_TOKEN"
http_headers = { "X-Key" = "SECRETHDR", Plain = "y" }
[mcp_servers.off]
command = "x"
enabled = false
[plugins."browser@openai-bundled"]
enabled = true
[plugins."old@market"]
enabled = false
[projects."/Users/ada/atlas"]
trust_level = "trusted"
[[extra]]
command = "ignored"
"#;
        let c = parse_codex_config(text);
        let dump = format!("{c:?}");
        for secret in ["SECRETARG", "SECRETENV", "SECRETURL", "SECRETHDR"] {
            assert!(!dump.contains(secret), "{secret} leaked");
        }
        let names: Vec<&str> = c.mcp.iter().map(|m| m.name.as_str()).collect();
        assert_eq!(
            names,
            vec!["docs.site", "node_repl", "off"],
            "a line inside a multi-line value is no table"
        );
        let node = c.mcp.iter().find(|m| m.name == "node_repl").unwrap();
        assert_eq!(node.target.as_deref(), Some("node"));
        assert_eq!(node.env_names, vec!["NODE_TOKEN", "OTHER"]);
        let docs = c.mcp.iter().find(|m| m.name == "docs.site").unwrap();
        assert_eq!(docs.transport, Transport::Http);
        assert_eq!(docs.target.as_deref(), Some("https://docs.example.com"));
        assert_eq!(docs.header_names, vec!["DOCS_TOKEN", "X-Key", "Plain"]);
        assert!(c.mcp.iter().find(|m| m.name == "off").unwrap().disabled);
        assert_eq!(
            c.plugins,
            vec![
                ("browser@openai-bundled".to_string(), true),
                ("old@market".to_string(), false)
            ]
        );
        assert_eq!(
            c.trust,
            vec![("/Users/ada/atlas".to_string(), "trusted".to_string())]
        );
        // Each top-level name once, an array of tables included, and never a value or a line inside one.
        assert_eq!(
            c.keys,
            vec!["model", "mcp_servers", "plugins", "projects", "extra"]
        );
        // What Codex runs when none is passed: the top-level `model` (a `model` inside a table is another one).
        assert_eq!(c.model.as_deref(), Some("gpt"));
        assert_eq!(c.effort, None);
        let e = parse_codex_config(
            "model_reasoning_effort = \"high\"\n[profiles.fast]\nmodel = \"other\"\n",
        );
        assert_eq!((e.model, e.effort.as_deref()), (None, Some("high")));
        assert!(c.launch.contains(&(
            "node_repl".to_string(),
            Some("/opt/homebrew/bin/node".to_string())
        )));
        assert!(c.launch.contains(&(
            "docs.site".to_string(),
            Some("https://docs.example.com".to_string())
        )));
        assert_eq!(c.launch.len(), c.mcp.len());
    }

    #[test]
    fn a_quoted_key_holding_an_equals_sign_is_read_and_a_cut_file_says_so() {
        let c = parse_codex_config("mcp_servers.\"a=b\".command = \"/tmp/x\"\n");
        assert_eq!(
            c.launch,
            vec![("a=b".to_string(), Some("/tmp/x".to_string()))]
        );
        assert!(!c.partial);
        let open = "args = [\n".to_string() + &"1,\n".repeat(500) + "]\n";
        assert!(
            parse_codex_config(&open).partial,
            "a value longer than the bound"
        );
    }

    #[test]
    fn broken_toml_never_panics() {
        for t in [
            "[",
            "[mcp_servers",
            "[mcp_servers.x\ncommand=",
            "a = \"\"\"\nunterminated",
            "[mcp_servers.x]\nenv = {",
            "\u{0}\u{1b}[",
            "=",
            "[a.]\nb=1",
        ] {
            let _ = parse_codex_config(t);
        }
        let huge = "[mcp_servers.x]\nenv = [\n".to_string() + &"1,\n".repeat(100_000);
        let _ = parse_codex_config(&huge);
    }

    #[test]
    fn ids_are_stable_and_hide_paths() {
        let a = capability_id(&["claude", "skill", "user", "ads"]);
        assert!(a.starts_with("cap_") && a.len() == 20);
        assert_eq!(a, capability_id(&["claude", "skill", "user", "ads"]));
        assert_ne!(a, capability_id(&["claude", "skill", "project", "ads"]));
    }
}
