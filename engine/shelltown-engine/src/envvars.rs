//! Environment variables of launched sessions (issue #29, decision 0019).
//!
//! **Closed list of allowed names** (security review of PR #35): any other name is refused. A deny list lets through
//! too many names that run code (command wrappers, sourced files, `*_OPTIONS`, `PAGER`, `EDITOR`, `XDG_CONFIG_HOME`…)
//! or send the token elsewhere (base URLs, tokens, certificates). Only the variables documented by Claude Code
//! whose effect is harmless remain: the network proxy, an extra certificate authority, caps and timeouts.
//! Values never leave the engine: not to a client, not into a log, not into a `Debug`. Only the names are shown
//! (`setup.get`), the values in clear only in the native gesture.
//! These are the variables chosen in Settings, set on top of everything else. The person's login-shell environment reaches the
//! sessions apart from this list (`login_env.rs`), with its own filter.
//! This file neither reads the environment nor the disk, nor launches anything: it validates strings.
use serde_json::{json, Value};
use shelltown_core::label::Label;
use std::fmt;

pub const ENV_MAX: usize = 16;
const NAME_MAX: usize = 64;
const VALUE_MAX: usize = 1024;

/// Allowed names, compared case-insensitively (proxies are written both ways).
/// Source : https://code.claude.com/docs/en/env-vars et https://code.claude.com/docs/en/network-config
const ALLOWED: &[&str] = &[
    // Corporate network: proxy (no SOCKS: Claude Code does not support it) and an extra certificate authority.
    "HTTP_PROXY",
    "HTTPS_PROXY",
    "NO_PROXY",
    "NODE_EXTRA_CA_CERTS",
    // Caps and timeouts, with no effect on security.
    "CLAUDE_CODE_MAX_OUTPUT_TOKENS",
    "MAX_THINKING_TOKENS",
    "BASH_DEFAULT_TIMEOUT_MS",
    "BASH_MAX_TIMEOUT_MS",
    "MCP_TIMEOUT",
    "MCP_TOOL_TIMEOUT",
];

/// The variables, with a `Debug` that shows nothing: a forgotten `{:?}` cannot log them.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct EnvVars(pub Vec<(String, String)>);

impl fmt::Debug for EnvVars {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "EnvVars({} variables)", self.0.len())
    }
}

impl EnvVars {
    pub fn names(&self) -> Vec<String> {
        self.0.iter().map(|(k, _)| k.clone()).collect()
    }
}

/// A name of the expected shape and in the closed list, or the reason for the refusal.
pub fn check_name(name: &str) -> Result<(), Label> {
    let mut chars = name.chars();
    let ok = chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && name.len() <= NAME_MAX
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_');
    if !ok {
        return Err(Label::new("setup.env_bad_name"));
    }
    if !ALLOWED.iter().any(|a| a.eq_ignore_ascii_case(name)) {
        return Err(Label::new("setup.env_not_allowed"));
    }
    Ok(())
}

/// A value: non-empty, bounded, with no null byte or control character.
pub fn check_value(value: &str) -> Result<(), Label> {
    if value.is_empty() || value.len() > VALUE_MAX || value.chars().any(char::is_control) {
        return Err(Label::new("setup.env_bad_value"));
    }
    Ok(())
}

pub fn check_pair(name: &str, value: &str) -> Result<(), Label> {
    check_name(name)?;
    check_value(value)
}

/// The saved list: `[{ "name": …, "value": … }]`, bounded, without duplicates, every pair valid.
pub fn parse(v: &Value) -> Option<EnvVars> {
    let list = v.as_array().filter(|a| a.len() <= ENV_MAX)?;
    let mut out: Vec<(String, String)> = Vec::new();
    for item in list {
        let name = item.get("name")?.as_str()?;
        let value = item.get("value")?.as_str()?;
        check_pair(name, value).ok()?;
        if out.iter().any(|(k, _)| k == name) {
            return None;
        }
        out.push((name.to_string(), value.to_string()));
    }
    Some(EnvVars(out))
}

pub fn to_json(vars: &EnvVars) -> Value {
    Value::Array(
        vars.0
            .iter()
            .map(|(k, v)| json!({ "name": k, "value": v }))
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_dangerous_name_is_refused_by_default() {
        let key = concat!("ANTHROPIC_", "API_KEY");
        let subscription_token = concat!("CLAUDE_CODE_", "OAUTH_TOKEN");
        let refreshing = concat!("CLAUDE_CODE_", "OAUTH_REFRESH_TOKEN");
        for n in [
            key,
            "anthropic_auth_token",
            "ANTHROPIC_BASE_URL",
            subscription_token,
            refreshing,
            "CLAUDE_CODE_SESSION_ACCESS_TOKEN",
            "CLAUDE_CODE_HOST_CREDS_FILE",
            "CLAUDE_CODE_CLIENT_CERT",
            "CLAUDE_CODE_CLIENT_KEY",
            "CLAUDE_CODE_API_BASE_URL",
            "CLAUDE_CODE_SHELL_PREFIX",
            "CLAUDE_CODE_USE_BEDROCK",
            "CLAUDE_CODE_USE_VERTEX",
            "CLAUDE_ENV_FILE",
            "SHELLOPTS",
            "PS4",
            "LESSOPEN",
            "PAGER",
            "EDITOR",
            "VISUAL",
            "GIT_SSH_COMMAND",
            "XDG_CONFIG_HOME",
            "RUSTC_WRAPPER",
            "OPENSSL_CONF",
            "NODE_OPTIONS",
            "NODE_PATH",
            "RUBYOPT",
            "MAVEN_OPTS",
            "CFLAGS",
            "AWS_ACCESS_KEY_ID",
            "AWS_BEARER_TOKEN_BEDROCK",
            "OPENAI_API_KEY",
            "OPENAI_BASE_URL",
            "CODEX_ACCESS_TOKEN",
            "CODEX_CA_CERTIFICATE",
            "CODEX_API_KEY",
            "CODEX_HOME",
            "DYLD_INSERT_LIBRARIES",
            "LD_PRELOAD",
            "BASH_ENV",
            "PYTHONPATH",
            "SSL_CERT_FILE",
            "NODE_TLS_REJECT_UNAUTHORIZED",
            "ALL_PROXY",
            "SOCKS_PROXY",
            "PATH",
            "HOME",
            "CLAUDE_CONFIG_DIR",
            "DISABLE_TELEMETRY",
            "SHELLTOWN_TEST_ENGINE_ARGS",
        ] {
            assert_eq!(
                check_name(n).unwrap_err().code,
                "setup.env_not_allowed",
                "{n}"
            );
        }
    }

    #[test]
    fn the_documented_harmless_names_pass_in_any_case() {
        for n in ALLOWED {
            assert!(check_name(n).is_ok(), "{n}");
        }
        for n in ["https_proxy", "http_proxy", "no_proxy", "Https_Proxy"] {
            assert!(check_name(n).is_ok(), "{n}");
        }
    }

    #[test]
    fn bad_shapes_and_values_are_refused() {
        for n in ["", "1A", "A-B", "A B", "A=B", "é"] {
            assert_eq!(check_name(n).unwrap_err().code, "setup.env_bad_name", "{n}");
        }
        assert!(check_name(&"A".repeat(65)).is_err());
        assert!(check_value("http://proxy.example.invalid:8080").is_ok());
        for v in ["", "a\nb", "a\0b", &"x".repeat(1025)] {
            assert!(check_value(v).is_err());
        }
    }

    #[test]
    fn the_saved_list_is_revalidated_and_never_printed() {
        let good = json!([{ "name": "HTTPS_PROXY", "value": "http://s3cr3t-user:pw@proxy.example.invalid:8080" }]);
        let vars = parse(&good).unwrap();
        assert_eq!(vars.names(), vec!["HTTPS_PROXY"]);
        let shown = format!("{vars:?}");
        assert!(!shown.contains("s3cr3t") && !shown.contains("HTTPS_PROXY"));
        // A tampered database row (name outside the list) grants no power.
        assert!(parse(&json!([{ "name": "NODE_OPTIONS", "value": "x" }])).is_none());
        assert!(parse(&json!([{ "name": "MCP_TIMEOUT", "value": "1" }, { "name": "MCP_TIMEOUT", "value": "2" }])).is_none());
        assert!(parse(&json!("x")).is_none());
    }
}
