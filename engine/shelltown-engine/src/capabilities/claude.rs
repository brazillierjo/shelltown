//! What Claude Code declares: the person's skills and commands, the MCP servers of `.claude.json`, installed plugins and what
//! they bring, and a repository's skills, commands and `.mcp.json`; then the settings that switch some of it off.
use super::found::{push, push_mcp, read_sources, Confine, Found, Place, Source, What};
use super::safe_read::{contained_dir, read_json, same_folder, walk_real, Json};
use super::{Declared, ProviderRead, ReadCtx, MAX_SMALL_BYTES};
use serde_json::Value;
use shelltown_core::capabilities::{clean_name, mcp_from_json};
use shelltown_core::protocol::*;
use std::collections::{HashMap, HashSet};
use std::path::Path;

/// Installed plugins read.
const MAX_PLUGINS: usize = 64;
/// `~/.claude.json` grows with every project the person opens: a generous cap.
const MAX_JSON_BYTES: u64 = 16 * 1024 * 1024;

/// What the person decided in their own files: read first, it decides how plugins and a repository's servers are listed.
#[derive(Default)]
struct Choices {
    /// `enabledPlugins` of the settings, by plugin.
    enabled_plugins: HashMap<String, bool>,
    /// `enableAllProjectMcpServers`: every server of a repository's `.mcp.json` is allowed.
    enable_all_project_mcp: bool,
    /// This project's servers of `.mcp.json` the person allowed, and those they refused (in `.claude.json`).
    enabled_json: HashSet<String>,
    disabled_json: HashSet<String>,
}

fn string_set(v: Option<&Value>) -> HashSet<String> {
    v.and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(clean_name)
        .collect()
}

/// Reads one Claude Code installed plugin: itself, its skills, commands and `.mcp.json` servers. The plugin folder must be inside
/// `<claude home>/plugins`: an `installed_plugins.json` that points elsewhere is ignored. Inside the plugin, every folder is confined to it.
fn read_plugin(
    id: &str,
    install: &Path,
    plugins_root: &Path,
    state: CapabilityItemState,
    scope: CapabilityItemScope,
    acc: &mut Declared,
    skipped: &mut u64,
) {
    let Some(real) = contained_dir(install, &[plugins_root.to_path_buf()]) else {
        *skipped += 1;
        return;
    };
    let plugin = clean_name(id.split('@').next().unwrap_or(id));
    let roots = [real.clone()];
    let own = Place {
        provider: CapabilityItemProvider::Claude,
        scope,
        state,
        allowed: &roots,
        plugin: None,
    };
    push(
        acc,
        &own,
        Found {
            kind: CapabilityItemKind::Plugin,
            name: plugin.clone(),
            description: None,
            from: format!("plugins/{id}"),
            keys: vec![plugin.clone(), id.to_string()],
            mcp: None,
        },
    );
    let inner = Place {
        scope: CapabilityItemScope::Plugin,
        plugin: Some(&plugin),
        ..own
    };
    let (skills_from, commands_from) = (format!("{plugin}/skills"), format!("{plugin}/commands"));
    let sources = [
        Source {
            what: What::Skills,
            parts: &["skills"],
            from: &skills_from,
        },
        Source {
            what: What::Commands,
            parts: &["commands"],
            from: &commands_from,
        },
    ];
    read_sources(&real, Confine::Roots, &sources, &inner, acc, skipped);
    // `.mcp.json` may be a link out: only a regular file is read.
    if let Json::Value(v) = read_json(&real.join(".mcp.json"), MAX_SMALL_BYTES) {
        // Both shapes exist: `{"mcpServers": {...}}` and the servers directly.
        push_mcp(
            acc,
            &inner,
            mcp_from_json(v.get("mcpServers").unwrap_or(&v)),
            &format!("{plugin}/.mcp.json"),
        );
    }
}

/// Everything Claude Code declares, in this order: the person's skills and commands, their settings and `.claude.json`, the
/// installed plugins, then the repository's own files.
pub(super) fn read_claude(ctx: &ReadCtx, acc: &mut Declared) -> ProviderRead {
    let mut stat = ProviderRead {
        present: ctx.claude_home.is_dir() || ctx.claude_json.is_file(),
        ..Default::default()
    };
    if !stat.present {
        return stat;
    }
    let mut skipped = 0u64;
    let roots = [ctx.home.clone(), ctx.claude_home.clone()];
    let user = Place {
        provider: CapabilityItemProvider::Claude,
        scope: CapabilityItemScope::User,
        state: CapabilityItemState::Available,
        allowed: &roots,
        plugin: None,
    };
    let sources = [
        Source {
            what: What::Skills,
            parts: &["skills"],
            from: ".claude/skills",
        },
        Source {
            what: What::Commands,
            parts: &["commands"],
            from: ".claude/commands",
        },
    ];
    read_sources(
        &ctx.claude_home,
        Confine::Roots,
        &sources,
        &user,
        acc,
        &mut skipped,
    );
    let mut choices = Choices::default();
    read_settings(ctx, &mut choices, &mut stat);
    read_claude_json(ctx, &user, &mut choices, acc, &mut stat);
    read_installed_plugins(ctx, &choices, acc, &mut stat, &mut skipped);
    if let Some(root) = ctx.root.as_deref() {
        read_repository(root, ctx.approved, &choices, acc, &mut skipped);
    }
    stat.skipped = skipped;
    stat
}

/// The person's settings: which plugins are on, and whether project MCP servers are allowed as a whole.
fn read_settings(ctx: &ReadCtx, choices: &mut Choices, stat: &mut ProviderRead) {
    match read_json(&ctx.claude_home.join("settings.json"), MAX_SMALL_BYTES) {
        Json::Value(s) => {
            if let Some(map) = s.get("enabledPlugins").and_then(Value::as_object) {
                for (k, v) in map {
                    if let Some(b) = v.as_bool() {
                        choices.enabled_plugins.insert(clean_name(k), b);
                    }
                }
            }
            choices.enable_all_project_mcp =
                s.get("enableAllProjectMcpServers").and_then(Value::as_bool) == Some(true);
        }
        Json::Bad => stat.unreadable = true,
        Json::Absent => {}
    }
}

/// `.claude.json`: the person's MCP servers and this project's local ones, and which of the repository's servers the
/// person allowed or refused.
fn read_claude_json(
    ctx: &ReadCtx,
    user: &Place,
    choices: &mut Choices,
    acc: &mut Declared,
    stat: &mut ProviderRead,
) {
    match read_json(&ctx.claude_json, MAX_JSON_BYTES) {
        Json::Value(c) => {
            if let Some(servers) = c.get("mcpServers") {
                push_mcp(acc, user, mcp_from_json(servers), ".claude.json");
            }
            if let Some(projects) = c.get("projects").and_then(Value::as_object) {
                let mut seen = HashSet::new();
                for folder in [ctx.root.as_ref(), ctx.cwd.as_ref()].into_iter().flatten() {
                    let key = folder.to_string_lossy().into_owned();
                    if !seen.insert(key.clone()) {
                        continue;
                    }
                    let Some(entry) = projects.get(&key) else {
                        continue;
                    };
                    if let Some(servers) = entry.get("mcpServers") {
                        let local = Place {
                            scope: CapabilityItemScope::Local,
                            ..*user
                        };
                        push_mcp(
                            acc,
                            &local,
                            mcp_from_json(servers),
                            ".claude.json (this project)",
                        );
                    }
                    choices
                        .enabled_json
                        .extend(string_set(entry.get("enabledMcpjsonServers")));
                    choices
                        .disabled_json
                        .extend(string_set(entry.get("disabledMcpjsonServers")));
                }
            }
        }
        Json::Bad => stat.unreadable = true,
        Json::Absent => {}
    }
}

/// Installed plugins: those installed for every project, and those installed for this one.
fn read_installed_plugins(
    ctx: &ReadCtx,
    choices: &Choices,
    acc: &mut Declared,
    stat: &mut ProviderRead,
    skipped: &mut u64,
) {
    let plugins_root = ctx.claude_home.join("plugins");
    match read_json(
        &plugins_root.join("installed_plugins.json"),
        MAX_SMALL_BYTES,
    ) {
        Json::Value(v) => {
            let installed = v.get("plugins").and_then(Value::as_object);
            for (id, installs) in installed.into_iter().flatten().take(MAX_PLUGINS) {
                let flag = choices.enabled_plugins.get(&clean_name(id)).copied();
                for inst in installs.as_array().into_iter().flatten().take(4) {
                    let scope = inst.get("scope").and_then(Value::as_str).unwrap_or("user");
                    let applies = scope == "user"
                        // Installed for one project: it belongs to that project only.
                        || match (inst.get("projectPath").and_then(Value::as_str), ctx.root.as_deref()) {
                            (Some(p), Some(root)) => same_folder(Path::new(p), root),
                            _ => false,
                        };
                    let Some(path) = inst
                        .get("installPath")
                        .and_then(Value::as_str)
                        .filter(|_| applies)
                    else {
                        continue;
                    };
                    let state = if flag == Some(false) {
                        CapabilityItemState::Disabled
                    } else {
                        CapabilityItemState::Available
                    };
                    let scope = if scope == "user" {
                        CapabilityItemScope::User
                    } else {
                        CapabilityItemScope::Project
                    };
                    read_plugin(
                        id,
                        Path::new(path),
                        &plugins_root,
                        state,
                        scope,
                        acc,
                        skipped,
                    );
                }
            }
        }
        Json::Bad => stat.unreadable = true,
        Json::Absent => {}
    }
}

/// The repository: skills, commands and `.mcp.json`. Listed always; loaded by Shelltown's sessions only once approved.
fn read_repository(
    root: &Path,
    approved: bool,
    choices: &Choices,
    acc: &mut Declared,
    skipped: &mut u64,
) {
    let state = if approved {
        CapabilityItemState::Available
    } else {
        CapabilityItemState::NeedsApproval
    };
    let project = Place {
        provider: CapabilityItemProvider::Claude,
        scope: CapabilityItemScope::Project,
        state,
        allowed: &[],
        plugin: None,
    };
    let sources = [
        Source {
            what: What::Skills,
            parts: &[".claude", "skills"],
            from: ".claude/skills",
        },
        Source {
            what: What::Commands,
            parts: &[".claude", "commands"],
            from: ".claude/commands",
        },
    ];
    read_sources(root, Confine::NoLinks, &sources, &project, acc, skipped);
    if walk_real(root, &[], false).is_some() {
        if let Json::Value(v) = read_json(&root.join(".mcp.json"), MAX_SMALL_BYTES) {
            for m in mcp_from_json(v.get("mcpServers").unwrap_or(&v)) {
                // Even in an approved repository, Claude Code itself asks before it uses a project server.
                let mut place = project;
                if state == CapabilityItemState::Available
                    && !(choices.enable_all_project_mcp || choices.enabled_json.contains(&m.name))
                {
                    place.state = CapabilityItemState::NeedsApproval;
                }
                if choices.disabled_json.contains(&m.name) {
                    place.state = CapabilityItemState::Disabled;
                }
                push_mcp(acc, &place, vec![m], ".mcp.json");
            }
        }
    }
}

/// Claude Code's switches, in settings-source order (the person's settings, then an approved repository's), even when the
/// capability comes from a plugin; then the servers `.claude.json` turns off for this project.
pub(super) fn apply_claude_management(ctx: &ReadCtx, acc: &mut Declared) {
    let mut settings = vec![ctx.claude_home.join("settings.json")];
    if ctx.approved {
        if let Some(root) = &ctx.root {
            for name in ["settings.json", "settings.local.json"] {
                if let Some(p) = walk_real(root, &[".claude", name], true) {
                    settings.push(p);
                }
            }
        }
    }
    for path in settings {
        let Json::Value(v) = read_json(&path, MAX_SMALL_BYTES) else {
            continue;
        };
        for c in &mut acc.cands {
            let i = &mut c.item;
            if i.provider != CapabilityItemProvider::Claude {
                continue;
            }
            let off = match i.kind {
                CapabilityItemKind::Skill => v
                    .get("skillOverrides")
                    .and_then(|v| v.get(&i.name))
                    .and_then(Value::as_str)
                    .map(|s| s == "off"),
                CapabilityItemKind::Plugin => v
                    .get("enabledPlugins")
                    .and_then(|v| v.get(c.keys.last().unwrap_or(&i.name)))
                    .and_then(Value::as_bool)
                    .map(|b| !b),
                CapabilityItemKind::McpServer if i.from == ".mcp.json" => {
                    let disabled = string_set(v.get("disabledMcpjsonServers"));
                    let enabled = string_set(v.get("enabledMcpjsonServers"));
                    if disabled.contains(&i.name) {
                        Some(true)
                    } else if enabled.contains(&i.name)
                        || v.get("enableAllProjectMcpServers").and_then(Value::as_bool)
                            == Some(true)
                    {
                        Some(false)
                    } else {
                        None
                    }
                }
                _ => None,
            };
            if let Some(off) = off {
                if off {
                    i.state = CapabilityItemState::Disabled;
                } else if i.state != CapabilityItemState::NeedsApproval || ctx.approved {
                    i.state = CapabilityItemState::Available;
                }
            }
        }
    }
    if let Json::Value(v) = read_json(&ctx.claude_json, MAX_JSON_BYTES) {
        let disabled = ctx.root.as_ref().and_then(|r| {
            v.get("projects")?
                .get(r.to_str()?)?
                .get("disabledMcpServers")
        });
        let disabled = string_set(disabled);
        for c in &mut acc.cands {
            if c.item.provider == CapabilityItemProvider::Claude
                && c.item.kind == CapabilityItemKind::McpServer
                && disabled.contains(&c.item.name)
            {
                c.item.state = CapabilityItemState::Disabled;
            }
        }
    }
}
