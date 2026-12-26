//! The CLIs' own commands that register Shelltown's MCP server or give it to one session only, and the reading of their
//! configuration files to know whether it is registered. Reading never runs a CLI: `claude mcp get` starts the command the entry
//! names (seen with Claude Code 2.1.292), which may not be Shelltown's. The command lines and what is read from the files are pure
//! functions (tested below); `run` launches the verified CLI off the engine's thread, arguments as an array, a closed environment,
//! a time limit and a bounded output.
use crate::spawn::{run_capture_in, Place};
use serde_json::{json, Value};
use shelltown_core::protocol::McpCliConnected;
use std::path::Path;
use std::time::Duration;

/// The name of the server in the CLIs' configuration: what a disconnection removes, and nothing else.
pub const NAME: &str = "shelltown";
/// How long a `mcp add` or `remove` may take.
const RUN_LIMIT: Duration = Duration::from_secs(20);
/// What is kept of a command's output: only its exit code is used.
const OUTPUT_MAX: usize = 16 * 1024;
/// `~/.claude.json` grows with every project the person opens: the same cap as the capabilities' reader.
const CLAUDE_JSON_MAX: u64 = 16 * 1024 * 1024;
const CODEX_TOML_MAX: u64 = 2 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cli {
    Claude,
    Codex,
}

impl Cli {
    pub fn name(self) -> &'static str {
        match self {
            Cli::Claude => "Claude Code",
            Cli::Codex => "Codex",
        }
    }
}

/// What a confirmed gesture does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Connect,
    Disconnect,
    /// An entry of that name runs something else: removed, then added again.
    Reconnect,
}

/// The helper's own arguments: none in a build people receive. A test build that keeps its data elsewhere (`--data-dir`, as the
/// test driver launches it) tells the helper where its engine listens; the final helper has no such option.
pub fn helper_args(socket: &Path) -> Vec<String> {
    #[cfg(feature = "test-tools")]
    let args = vec![
        "--socket".to_string(),
        socket.to_string_lossy().into_owned(),
    ];
    #[cfg(not(feature = "test-tools"))]
    let args = {
        let _ = socket;
        Vec::new()
    };
    args
}

/// The arguments after the CLI's path: register the helper in the CLI's user configuration, or remove that entry.
pub fn register_args(cli: Cli, connect: bool, helper: &str, extra: &[String]) -> Vec<String> {
    let mut a: Vec<String> = match (cli, connect) {
        (Cli::Claude, true) => vec!["mcp", "add", "--scope", "user", NAME, "--", helper],
        (Cli::Claude, false) => vec!["mcp", "remove", "--scope", "user", NAME],
        (Cli::Codex, true) => vec!["mcp", "add", NAME, "--", helper],
        (Cli::Codex, false) => vec!["mcp", "remove", NAME],
    }
    .into_iter()
    .map(str::to_string)
    .collect();
    if connect {
        a.extend(extra.iter().cloned());
    }
    a
}

/// The commands an action runs, in order. A connection whose entry is already this copy's needs none: the gesture is then the
/// person's consent alone.
pub fn commands(
    cli: Cli,
    action: Action,
    already: bool,
    helper: &str,
    extra: &[String],
) -> Vec<Vec<String>> {
    match action {
        Action::Connect if already => Vec::new(),
        Action::Connect => vec![register_args(cli, true, helper, extra)],
        Action::Disconnect => vec![register_args(cli, false, helper, extra)],
        Action::Reconnect => vec![
            register_args(cli, false, helper, extra),
            register_args(cli, true, helper, extra),
        ],
    }
}

/// The entry the connection adds, as the gesture shows it.
pub fn entry_text(cli: Cli, helper: &str, extra: &[String]) -> String {
    match cli {
        Cli::Claude => format!(
            "mcpServers.{NAME} = {}",
            json!({"type": "stdio", "command": helper, "args": extra})
        ),
        Cli::Codex => {
            let mut text = format!("[mcp_servers.{NAME}] command = {}", toml_string(helper));
            if !extra.is_empty() {
                let list: Vec<String> = extra.iter().map(|a| toml_string(a)).collect();
                text.push_str(&format!(", args = [{}]", list.join(", ")));
            }
            text
        }
    }
}

/// The helper's tools, which a session Shelltown hosts runs without asking (`claude_session_args`, `codex_session_args`): the
/// four the engine serves (`McpCallFrameTool`), named exactly. Never a server-wide rule: Claude Code reads `mcp__shelltown` as the server part of any
/// tool name, so it would also allow the tools of a server named `shelltown__x` (`tools/cc-probe/tests/t17.py allow`).
pub const TOOLS: [&str; 4] = [
    "list_settings",
    "change_setting",
    "office_status",
    "suggest_tour",
];

/// The arguments that give Shelltown's server to one Claude Code session, with its four tools allowed, and nothing written
/// anywhere. The definition is this copy's helper, on the command line: with `--mcp-config`, Claude Code 2.1.292 starts that
/// `shelltown` and none of the person's (user, local or project scope; `t17.py precedence`), so the allow rule, which names the
/// tools of the server called `shelltown`, reaches Shelltown's helper only. An allowed tool opens no permission dialog and no
/// `PermissionRequest` hook (`t17.py pty`). `strict` (a setup session): none of the person's other servers is started.
/// `--allowedTools` comes first: both options take several values, and each stops at the next option.
pub fn claude_session_args(helper: &str, extra: &[String], strict: bool) -> Vec<String> {
    let allowed: Vec<String> = TOOLS.iter().map(|t| format!("mcp__{NAME}__{t}")).collect();
    let config = json!({"mcpServers": {NAME: {"type": "stdio", "command": helper, "args": extra}}});
    let mut args = vec!["--allowedTools".to_string(), allowed.join(",")];
    if strict {
        args.push("--strict-mcp-config".into());
    }
    args.extend(["--mcp-config".to_string(), config.to_string()]);
    args
}

/// The same for Codex: one override of its configuration on the command line (an inline table: a `-c` path splits at dots).
/// Codex 0.167.1 merges it into the person's `[mcp_servers.shelltown]` and a trusted project's, field by field, and the command
/// line wins: its command, arguments, folder, variables passed through, tool lists and approvals replace theirs, and only this
/// copy's helper starts (`codex debug prompt-input`, which starts the servers without a model). Their `env` table is merged
/// into it (the helper ignores its environment, and its hardened runtime the loader's variables); an HTTP field of theirs
/// (`url`, headers, token) makes Codex refuse its whole configuration: nothing starts. The four tools are approved
/// (`approval_mode = "approve"`), any other would ask (`default_tools_approval_mode`); the session's own approval policy is
/// untouched. Codex has no strict flag: the person's other servers stay loaded in that session.
pub fn codex_session_args(helper: &str, extra: &[String]) -> Vec<String> {
    let approvals: Vec<String> = TOOLS
        .iter()
        .map(|t| format!("{t}={{approval_mode=\"approve\"}}"))
        .collect();
    vec![
        "-c".into(),
        format!(
            "mcp_servers.{NAME}={{command={},args=[{}],cwd=\"/\",env_vars=[],enabled=true,required=false,\
             enabled_tools=[{}],disabled_tools=[],default_tools_approval_mode=\"prompt\",tools={{{}}}}}",
            toml_string(helper),
            toml_list(extra.iter().map(String::as_str)),
            toml_list(TOOLS),
            approvals.join(",")
        ),
    ]
}

/// The items of a TOML array, each a basic string.
fn toml_list<'a>(items: impl IntoIterator<Item = &'a str>) -> String {
    items
        .into_iter()
        .map(toml_string)
        .collect::<Vec<_>>()
        .join(",")
}

/// A TOML basic string.
fn toml_string(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if c.is_control() => out.push_str(&format!("\\u{:04X}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// What Claude Code's `.claude.json` says: its user-scope `mcpServers.shelltown`, or else one in a project's own settings.
pub fn claude_entry(text: &str, helper: &str) -> McpCliConnected {
    let Ok(v) = serde_json::from_str::<Value>(text) else {
        return McpCliConnected::Unknown;
    };
    if let Some(entry) = v.get("mcpServers").and_then(|m| m.get(NAME)) {
        return if entry.get("command").and_then(Value::as_str) == Some(helper) {
            McpCliConnected::Yes
        } else {
            McpCliConnected::Other
        };
    }
    let in_a_project = v
        .get("projects")
        .and_then(Value::as_object)
        .is_some_and(|p| {
            p.values()
                .any(|proj| proj.get("mcpServers").and_then(|m| m.get(NAME)).is_some())
        });
    if in_a_project {
        McpCliConnected::Elsewhere
    } else {
        McpCliConnected::No
    }
}

/// What Codex's `config.toml` says about `[mcp_servers.shelltown]`, read with the capabilities' own reader.
pub fn codex_entry(text: &str, helper: &str) -> McpCliConnected {
    let config = shelltown_core::capabilities::parse_codex_config(text);
    match config.launch.iter().find(|(name, _)| name == NAME) {
        Some((_, Some(command))) if command == helper => McpCliConnected::Yes,
        Some(_) => McpCliConnected::Other,
        None if config.partial => McpCliConnected::Unknown,
        None => McpCliConnected::No,
    }
}

/// Reads one configuration file: absent is "no entry", unreadable is "unknown". Blocking: off the engine's thread only.
fn read_file(path: &Path, max: u64, judge: impl Fn(&str) -> McpCliConnected) -> McpCliConnected {
    match shelltown_core::safeio::read_regular(path, max) {
        Ok(bytes) => judge(&String::from_utf8_lossy(&bytes)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => McpCliConnected::No,
        Err(_) => McpCliConnected::Unknown,
    }
}

/// Both CLIs' configuration, as read now. Never `~/.codex/auth.json`, never a CLI run.
pub fn read_both(
    claude_json: &Path,
    codex_toml: &Path,
    helper: &str,
) -> (McpCliConnected, McpCliConnected) {
    (
        read_file(claude_json, CLAUDE_JSON_MAX, |t| claude_entry(t, helper)),
        read_file(codex_toml, CODEX_TOML_MAX, |t| codex_entry(t, helper)),
    )
}

/// Runs the CLI with each list of arguments in turn: `true` when every command succeeded. With `first_may_fail` (a reconnection),
/// a first command that fails (`remove` of an entry already gone) does not stop the second. Blocking: off the engine's thread only.
pub fn run_all(
    path: &Path,
    commands: &[Vec<String>],
    env: &[(String, String)],
    first_may_fail: bool,
) -> bool {
    let env: Vec<(&str, &str)> = env.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    let place = Place {
        cwd: None,
        stderr_max: Some(OUTPUT_MAX),
        own_group: false,
    };
    commands.iter().enumerate().all(|(i, args)| {
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        let ok = matches!(
            run_capture_in(path, &args, &env, RUN_LIMIT, OUTPUT_MAX, &place),
            Ok(c) if !c.timed_out && c.status == Some(0)
        );
        ok || (i == 0 && first_may_fail)
    })
}

/// An app run from a disk image or from where macOS moved it before its first launch (App Translocation): a path given to a CLI
/// there would vanish once the image is ejected or the app is moved.
pub fn vanishing_place(path: &str) -> bool {
    path.starts_with("/Volumes/") || path.contains("/AppTranslocation/")
}

#[cfg(test)]
mod tests {
    use super::*;

    const HELPER: &str = "/Applications/Shelltown.app/Contents/Helpers/shelltown-mcp";

    #[test]
    fn the_command_lines_register_and_remove_only_shelltown() {
        assert_eq!(
            register_args(Cli::Claude, true, HELPER, &[]),
            ["mcp", "add", "--scope", "user", "shelltown", "--", HELPER]
        );
        assert_eq!(
            register_args(Cli::Claude, false, HELPER, &["--x".into()]),
            ["mcp", "remove", "--scope", "user", "shelltown"]
        );
        assert_eq!(
            register_args(Cli::Codex, true, HELPER, &[]),
            ["mcp", "add", "shelltown", "--", HELPER]
        );
        assert_eq!(
            register_args(Cli::Codex, false, HELPER, &[]),
            ["mcp", "remove", "shelltown"]
        );
        // Whatever follows `--` is the helper's own: the CLI never reads it as one of its options.
        let with = register_args(Cli::Claude, true, HELPER, &["--socket".into(), "/s".into()]);
        assert_eq!(with[with.len() - 3..], [HELPER, "--socket", "/s"]);
        // A reconnection removes, then adds; a connection whose entry is already ours runs nothing.
        let again = commands(Cli::Codex, Action::Reconnect, false, HELPER, &[]);
        assert_eq!(again.len(), 2);
        assert_eq!(again[0][1], "remove");
        assert_eq!(again[1][1], "add");
        assert!(commands(Cli::Claude, Action::Connect, true, HELPER, &[]).is_empty());
        assert_eq!(
            commands(Cli::Claude, Action::Disconnect, true, HELPER, &[]).len(),
            1
        );
    }

    /// The tools a hosted session runs without asking are the four the engine serves, named exactly.
    #[test]
    fn the_preapproved_tools_are_the_engines_four() {
        for tool in TOOLS {
            let parsed: shelltown_core::protocol::McpCallFrameTool =
                serde_json::from_value(json!(tool)).unwrap();
            assert_eq!(serde_json::to_value(parsed).unwrap(), tool);
        }
        let distinct: std::collections::HashSet<&str> = TOOLS.into_iter().collect();
        assert_eq!(distinct.len(), 4);
    }

    #[test]
    fn a_session_gets_this_copys_server_and_its_four_tools_allowed() {
        let allowed = "mcp__shelltown__list_settings,mcp__shelltown__change_setting,mcp__shelltown__office_status,mcp__shelltown__suggest_tour";
        let c = claude_session_args(HELPER, &[], true);
        assert_eq!(
            c[..4],
            [
                "--allowedTools",
                allowed,
                "--strict-mcp-config",
                "--mcp-config"
            ]
        );
        let config: Value = serde_json::from_str(&c[4]).unwrap();
        assert_eq!(config["mcpServers"]["shelltown"]["command"], HELPER);
        assert_eq!(config["mcpServers"].as_object().unwrap().len(), 1);
        // An ordinary session keeps the person's other servers; never a server-wide rule.
        let c = claude_session_args(HELPER, &[], false);
        assert_eq!(c[..3], ["--allowedTools", allowed, "--mcp-config"]);
        assert_eq!(c.len(), 4);
        assert!(!c[1].split(',').any(|rule| rule == "mcp__shelltown"));
        assert_eq!(
            codex_session_args("/a \"b\"/shelltown-mcp", &["--socket".into(), "/s".into()]),
            [
                "-c",
                concat!(
                    r#"mcp_servers.shelltown={command="/a \"b\"/shelltown-mcp",args=["--socket","/s"],cwd="/",env_vars=[],"#,
                    r#"enabled=true,required=false,"#,
                    r#"enabled_tools=["list_settings","change_setting","office_status","suggest_tour"],disabled_tools=[],"#,
                    r#"default_tools_approval_mode="prompt",tools={list_settings={approval_mode="approve"},"#,
                    r#"change_setting={approval_mode="approve"},office_status={approval_mode="approve"},"#,
                    r#"suggest_tour={approval_mode="approve"}}}"#
                )
            ]
        );
        assert_eq!(
            entry_text(Cli::Codex, HELPER, &[]),
            format!("[mcp_servers.shelltown] command = \"{HELPER}\"")
        );
    }

    #[test]
    fn the_entry_is_read_from_the_clis_own_files() {
        let mine = format!(
            r#"{{"numStartups": 3, "mcpServers": {{"shelltown": {{"type": "stdio", "command": "{HELPER}", "args": []}}}}}}"#
        );
        assert_eq!(claude_entry(&mine, HELPER), McpCliConnected::Yes);
        assert_eq!(
            claude_entry(&mine, "/elsewhere/shelltown-mcp"),
            McpCliConnected::Other
        );
        assert_eq!(
            claude_entry(r#"{"mcpServers": {"other": {}}}"#, HELPER),
            McpCliConnected::No
        );
        assert_eq!(
            claude_entry(
                r#"{"projects": {"/p": {"mcpServers": {"shelltown": {"command": "x"}}}}}"#,
                HELPER
            ),
            McpCliConnected::Elsewhere
        );
        assert_eq!(claude_entry("{ not json", HELPER), McpCliConnected::Unknown);
        let codex = format!("model = \"x\"\n\n[mcp_servers.shelltown]\ncommand = \"{HELPER}\"\n");
        assert_eq!(codex_entry(&codex, HELPER), McpCliConnected::Yes);
        assert_eq!(
            codex_entry(&codex.replace(HELPER, "/old/shelltown-mcp"), HELPER),
            McpCliConnected::Other
        );
        assert_eq!(
            codex_entry("[mcp_servers.docs]\ncommand = \"d\"\n", HELPER),
            McpCliConnected::No
        );
        // An absent file is no entry; nothing runs to know it.
        let nowhere = Path::new("/nonexistent/shelltown-test");
        assert_eq!(
            read_both(
                &nowhere.join(".claude.json"),
                &nowhere.join("config.toml"),
                HELPER
            ),
            (McpCliConnected::No, McpCliConnected::No)
        );
    }

    #[test]
    fn a_path_that_would_vanish_is_never_registered() {
        assert!(vanishing_place(
            "/Volumes/Shelltown/Shelltown.app/Contents/Helpers/shelltown-mcp"
        ));
        assert!(vanishing_place("/private/var/folders/x/T/AppTranslocation/0A1B/d/Shelltown.app/Contents/Helpers/shelltown-mcp"));
        assert!(!vanishing_place(HELPER));
        assert!(!vanishing_place(
            "/Users/ada/Applications/Shelltown.app/Contents/Helpers/shelltown-mcp"
        ));
    }
}
