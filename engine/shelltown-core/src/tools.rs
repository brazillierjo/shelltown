//! Classification of tools for the bar: generic icon, never a logo, and a safe identifier.
use crate::fingerprint::sha256_hex;
use crate::neutralize::neutralize_line;
use crate::protocol::{ToolIcon, ToolStatKind};

/// What we know about a tool from its name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolClass {
    pub icon: ToolIcon,
    pub kind: ToolStatKind,
    pub mcp_server: Option<String>,
}

/// The name comes from a transcript: it is hostile. It is only used to pick an icon.
pub fn classify_tool(name: &str) -> ToolClass {
    if let Some(rest) = name.strip_prefix("mcp__") {
        let server = rest.split("__").next().unwrap_or("");
        return ToolClass {
            icon: ToolIcon::Mcp,
            kind: ToolStatKind::McpTool,
            mcp_server: Some(neutralize_line(server, 64)),
        };
    }
    let icon = match name {
        "Bash" | "BashOutput" | "KillBash" | "KillShell" => ToolIcon::Terminal,
        "Read" => ToolIcon::FileRead,
        "Edit" | "MultiEdit" => ToolIcon::FileEdit,
        "Write" => ToolIcon::FileWrite,
        "Glob" | "Grep" | "LS" => ToolIcon::FileSearch,
        "WebSearch" => ToolIcon::WebSearch,
        "WebFetch" => ToolIcon::WebFetch,
        "Agent" | "Task" => ToolIcon::Agent,
        "TodoWrite" | "TaskCreate" | "TaskUpdate" | "TaskList" | "TaskGet" | "TaskOutput"
        | "TaskStop" => ToolIcon::TaskList,
        "ExitPlanMode" | "EnterPlanMode" => ToolIcon::Plan,
        "AskUserQuestion" => ToolIcon::Question,
        "NotebookEdit" | "NotebookRead" => ToolIcon::Notebook,
        "Skill" => ToolIcon::Skill,
        "SendMessage" => ToolIcon::Message,
        "EnterWorktree" | "ExitWorktree" => ToolIcon::Worktree,
        "CronCreate" | "CronDelete" | "CronList" | "ScheduleWakeup" => ToolIcon::Schedule,
        _ => {
            return ToolClass {
                icon: ToolIcon::Generic,
                kind: ToolStatKind::Other,
                mcp_server: None,
            };
        }
    };
    ToolClass {
        icon,
        kind: ToolStatKind::Builtin,
        mcp_server: None,
    }
}

/// Identifier of a bar entry. Matches `^tol_[A-Za-z0-9_-]{1,64}$`, even for a hostile name.
pub fn tool_id(name: &str) -> String {
    let lower = name.to_ascii_lowercase();
    let clean = !lower.is_empty()
        && lower.len() <= 64
        && lower
            .bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_' || c == b'-');
    if clean {
        return format!("tol_{lower}");
    }
    let mut safe: String = lower
        .chars()
        .map(|c| {
            if c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .take(40)
        .collect();
    if safe.is_empty() {
        safe.push('x');
    }
    let hash = sha256_hex(name.as_bytes());
    format!("tol_{safe}_{}", &hash[..12])
}
