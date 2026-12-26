//! What Codex declares: the person's skills (with its own `.system` ones), custom prompts, and the MCP servers and plugins of
//! `config.toml`; a repository's skills and configuration, loaded only in a folder Codex trusts; then its skill switches.
use super::found::{push, push_mcp, read_sources, Confine, Found, Place, Source, What};
use super::safe_read::{same_folder, walk_real};
use super::{Declared, ProviderRead, ReadCtx, MAX_SMALL_BYTES};
use shelltown_core::capabilities::parse_codex_config;
use shelltown_core::protocol::*;
use shelltown_core::safeio::read_regular;
use std::path::Path;

/// Everything Codex declares: the person's skills, prompts and `config.toml`, then a repository's files, available only in a
/// folder Codex trusts.
pub(super) fn read_codex(ctx: &ReadCtx, acc: &mut Declared) -> ProviderRead {
    let mut stat = ProviderRead {
        present: ctx.codex_dir.is_dir(),
        ..Default::default()
    };
    if !stat.present {
        return stat;
    }
    let mut skipped = 0u64;
    let roots = [ctx.home.clone(), ctx.codex_dir.clone()];
    let user = Place {
        provider: CapabilityItemProvider::Codex,
        scope: CapabilityItemScope::User,
        state: CapabilityItemState::Available,
        allowed: &roots,
        plugin: None,
    };
    // Custom prompts are Codex's slash commands.
    let sources = [
        Source {
            what: What::SkillsAndSystem,
            parts: &["skills"],
            from: ".codex/skills",
        },
        Source {
            what: What::Commands,
            parts: &["prompts"],
            from: ".codex/prompts",
        },
    ];
    read_sources(
        &ctx.codex_dir,
        Confine::Roots,
        &sources,
        &user,
        acc,
        &mut skipped,
    );
    let mut trusted = false;
    match read_regular(&ctx.codex_dir.join("config.toml"), MAX_SMALL_BYTES) {
        Ok(bytes) => {
            let cfg = parse_codex_config(&String::from_utf8_lossy(&bytes));
            push_mcp(acc, &user, cfg.mcp, ".codex/config.toml");
            for (id, on) in cfg.plugins {
                let name = id.split('@').next().unwrap_or(&id).to_string();
                let place = Place {
                    state: if on {
                        CapabilityItemState::Available
                    } else {
                        CapabilityItemState::Disabled
                    },
                    ..user
                };
                push(
                    acc,
                    &place,
                    Found {
                        kind: CapabilityItemKind::Plugin,
                        name: name.clone(),
                        description: None,
                        from: format!(".codex/config.toml ({id})"),
                        keys: vec![name, id],
                        mcp: None,
                    },
                );
            }
            if let Some(root) = ctx.root.as_deref() {
                trusted = cfg.trust.iter().any(|(folder, level)| {
                    level == "trusted" && same_folder(Path::new(folder), root)
                });
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(_) => stat.unreadable = true,
    }
    if let Some(root) = ctx.root.as_deref() {
        // Codex loads a project's configuration and skills only for a folder it trusts.
        let state = if trusted {
            CapabilityItemState::Available
        } else {
            CapabilityItemState::NeedsApproval
        };
        let project = Place {
            provider: CapabilityItemProvider::Codex,
            scope: CapabilityItemScope::Project,
            state,
            allowed: &[],
            plugin: None,
        };
        let sources = [Source {
            what: What::Skills,
            parts: &[".agents", "skills"],
            from: ".agents/skills",
        }];
        read_sources(
            root,
            Confine::NoLinks,
            &sources,
            &project,
            acc,
            &mut skipped,
        );
        if let Some(dir) = walk_real(root, &[".codex"], false) {
            if let Ok(bytes) = read_regular(&dir.join("config.toml"), MAX_SMALL_BYTES) {
                push_mcp(
                    acc,
                    &project,
                    parse_codex_config(&String::from_utf8_lossy(&bytes)).mcp,
                    ".codex/config.toml",
                );
            }
        }
    }
    stat.skipped = skipped;
    stat
}

/// Codex's `[[skills.config]]` switches: the person's `config.toml`, then an approved repository's.
pub(super) fn apply_codex_management(ctx: &ReadCtx, acc: &mut Declared) {
    let mut paths = vec![ctx.codex_dir.join("config.toml")];
    if ctx.approved {
        if let Some(root) = &ctx.root {
            if let Some(p) = walk_real(root, &[".codex", "config.toml"], true) {
                paths.push(p);
            }
        }
    }
    for path in paths {
        let Ok(bytes) = read_regular(&path, MAX_SMALL_BYTES) else {
            continue;
        };
        let text = String::from_utf8_lossy(&bytes);
        let mut skill = None;
        let mut enabled = None;
        let apply = |skill: &Option<String>, enabled: Option<bool>, acc: &mut Declared| {
            if let (Some(name), Some(on)) = (skill, enabled) {
                for c in &mut acc.cands {
                    if c.item.provider == CapabilityItemProvider::Codex
                        && c.item.kind == CapabilityItemKind::Skill
                        && c.item.name == *name
                    {
                        c.item.state = if on {
                            CapabilityItemState::Available
                        } else {
                            CapabilityItemState::Disabled
                        };
                    }
                }
            }
        };
        for line in text.lines().chain(std::iter::once("[end]")) {
            let s = line.trim();
            if s.starts_with('[') {
                apply(&skill, enabled, acc);
                skill = None;
                enabled = None;
            }
            if s == "[[skills.config]]" {
                skill = Some(String::new());
            }
            if skill.is_some() {
                if let Some((k, v)) = s.split_once('=') {
                    match k.trim() {
                        "name" => skill = serde_json::from_str(v.trim()).ok(),
                        "enabled" => {
                            enabled = v.split('#').next().and_then(|s| s.trim().parse().ok());
                        }
                        _ => {}
                    }
                }
            }
        }
    }
}
