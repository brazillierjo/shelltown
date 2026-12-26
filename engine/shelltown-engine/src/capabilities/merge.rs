//! What a live session reported, set against what is declared: loaded, not loaded, or known only from the session. Then the
//! answer's order and bounds, and how each provider's files read.
use super::{Cand, Live, ProviderRead};
use shelltown_core::capabilities::{capability_id, clean_name, MAX_ITEMS};
use shelltown_core::memory::clean_line;
use shelltown_core::protocol::*;
use std::collections::{HashMap, HashSet};

pub(super) struct Merged {
    pub(super) items: Vec<CapabilityItem>,
    pub(super) truncated: bool,
    pub(super) other_commands: u64,
}

fn kind_rank(k: CapabilityItemKind) -> u8 {
    match k {
        CapabilityItemKind::Skill => 0,
        CapabilityItemKind::Command => 1,
        CapabilityItemKind::McpServer => 2,
        CapabilityItemKind::Plugin => 3,
    }
}

fn session_item(kind: CapabilityItemKind, name: &str, status: Option<String>) -> CapabilityItem {
    let name = clean_name(name);
    CapabilityItem {
        id: capability_id(&["claude", &format!("{kind:?}"), "session", &name]),
        provider: CapabilityItemProvider::Claude,
        kind,
        name,
        description: None,
        scope: CapabilityItemScope::Session,
        from: String::new(),
        state: CapabilityItemState::Loaded,
        status,
        transport: None,
        target: None,
        env_names: Vec::new(),
        header_names: Vec::new(),
    }
}

/// Puts what the live session reported next to what is declared (no session reports anything today: `live` is `None`).
pub(super) fn merge(declared: Vec<Cand>, live: Option<&Live>) -> Merged {
    let mut items: Vec<CapabilityItem> = Vec::new();
    let mut other_commands = 0u64;
    let Some(live) = live.filter(|l| l.reported) else {
        items.extend(declared.into_iter().map(|c| c.item));
        return finish(items, 0);
    };
    let skills: HashSet<&str> = live.skills.iter().flatten().map(String::as_str).collect();
    let commands: HashSet<&str> = live.commands.iter().map(String::as_str).collect();
    let mcp: HashMap<&str, &str> = live
        .mcp
        .iter()
        .map(|(n, s)| (n.as_str(), s.as_str()))
        .collect();
    let plugins: HashSet<&str> = live.plugins.iter().flatten().map(String::as_str).collect();
    let mut matched: HashSet<String> = HashSet::new();
    for mut c in declared {
        if c.item.provider != CapabilityItemProvider::Claude {
            items.push(c.item);
            continue;
        }
        let hit = |set: &HashSet<&str>| c.keys.iter().find(|k| set.contains(k.as_str())).cloned();
        match c.item.kind {
            CapabilityItemKind::Skill => {
                // Recent versions list skills with the commands; `skills` alone tells which are skills.
                let found = hit(&skills).or_else(|| hit(&commands));
                let known = live.skills.is_some();
                if let Some(k) = found {
                    matched.insert(k);
                    c.item.state = CapabilityItemState::Loaded;
                } else if known && c.item.state == CapabilityItemState::Available {
                    c.item.state = CapabilityItemState::NotLoaded;
                }
            }
            CapabilityItemKind::Command => {
                if let Some(k) = hit(&commands) {
                    matched.insert(k);
                    c.item.state = CapabilityItemState::Loaded;
                } else if !commands.is_empty() && c.item.state == CapabilityItemState::Available {
                    c.item.state = CapabilityItemState::NotLoaded;
                }
            }
            CapabilityItemKind::McpServer => {
                if let Some((k, status)) = c
                    .keys
                    .iter()
                    .find_map(|k| mcp.get(k.as_str()).map(|s| (k.clone(), *s)))
                {
                    matched.insert(k);
                    c.item.state = CapabilityItemState::Loaded;
                    c.item.status = Some(clean_line(status, 40));
                } else if c.item.state == CapabilityItemState::Available {
                    c.item.state = CapabilityItemState::NotLoaded;
                }
            }
            CapabilityItemKind::Plugin => {
                if let Some(k) = hit(&plugins) {
                    matched.insert(k);
                    c.item.state = CapabilityItemState::Loaded;
                } else if live.plugins.is_some() && c.item.state == CapabilityItemState::Available {
                    c.item.state = CapabilityItemState::NotLoaded;
                }
            }
        }
        items.push(c.item);
    }
    // What the session loaded and no file explains: connectors of the account, built-ins, other sources.
    for s in live.skills.iter().flatten() {
        if !matched.contains(s) {
            items.push(session_item(CapabilityItemKind::Skill, s, None));
        }
    }
    for (name, status) in &live.mcp {
        if !matched.contains(name) {
            items.push(session_item(
                CapabilityItemKind::McpServer,
                name,
                Some(clean_line(status, 40)),
            ));
        }
    }
    for p in live.plugins.iter().flatten() {
        if !matched.contains(p) {
            items.push(session_item(CapabilityItemKind::Plugin, p, None));
        }
    }
    for c in &live.commands {
        if !matched.contains(c) && !skills.contains(c.as_str()) {
            other_commands += 1;
        }
    }
    finish(items, other_commands)
}

pub(super) fn finish(mut items: Vec<CapabilityItem>, other_commands: u64) -> Merged {
    items.sort_by(|a, b| {
        (
            a.provider as u8,
            kind_rank(a.kind),
            a.name.to_lowercase(),
            a.scope as u8,
        )
            .cmp(&(
                b.provider as u8,
                kind_rank(b.kind),
                b.name.to_lowercase(),
                b.scope as u8,
            ))
    });
    // The same capability declared twice with the same origin (a plugin listed twice) shows once.
    items.dedup_by(|a, b| a.id == b.id);
    let truncated = items.len() > MAX_ITEMS;
    items.truncate(MAX_ITEMS);
    Merged {
        items,
        truncated,
        other_commands,
    }
}

pub(super) fn provider_out(
    provider: CapabilityProviderProvider,
    r: ProviderRead,
) -> CapabilityProvider {
    CapabilityProvider {
        provider,
        status: if !r.present {
            CapabilityProviderStatus::NotInstalled
        } else if r.unreadable {
            CapabilityProviderStatus::Unreadable
        } else {
            CapabilityProviderStatus::Ok
        },
        skipped: r.skipped,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capabilities::safe_read::MAX_DIR_ENTRIES;
    use crate::capabilities::tests::{full, skill, write, Fixture};

    #[test]
    fn what_the_session_loaded_is_set_against_what_is_configured() {
        use CapabilityItemKind as K;
        use CapabilityItemState as St;
        let f = Fixture::new("live");
        full(&f);
        let d = f.read(true);
        let live = Live {
            reported: true,
            skills: Some(vec![
                "ads".into(),
                "tools:lint-fix".into(),
                "claude.ai-skill".into(),
            ]),
            commands: vec![
                "ads".into(),
                "standup".into(),
                "tools:lint-fix".into(),
                "help".into(),
                "clear".into(),
                "compact".into(),
            ],
            mcp: vec![
                ("docs".into(), "connected".into()),
                ("plugin:tools:lintd".into(), "failed".into()),
                ("claude.ai Gmail".into(), "needs-auth".into()),
            ],
            plugins: Some(vec!["tools".into()]),
        };
        let m = merge(d.cands, Some(&live));
        let get = |kind: K, name: &str| {
            m.items
                .iter()
                .find(|i| i.kind == kind && i.name == name)
                .unwrap_or_else(|| panic!("{name}"))
        };
        assert_eq!(get(K::Skill, "ads").state, St::Loaded);
        assert_eq!(
            get(K::Skill, "lint-fix").state,
            St::Loaded,
            "a plugin skill is called plugin:name by the session"
        );
        assert_eq!(get(K::Command, "standup").state, St::Loaded);
        assert_eq!(get(K::Command, "team:deploy").state, St::NotLoaded);
        assert_eq!(
            get(K::McpServer, "docs").status.as_deref(),
            Some("connected")
        );
        assert_eq!(get(K::McpServer, "lintd").state, St::Loaded);
        assert_eq!(get(K::McpServer, "lintd").status.as_deref(), Some("failed"));
        assert_eq!(get(K::McpServer, "private").state, St::NotLoaded);
        assert_eq!(get(K::Plugin, "tools").state, St::Loaded);
        // Disabled stays disabled; Codex is not judged by a Claude session.
        assert_eq!(get(K::Plugin, "off").state, St::Disabled);
        assert_eq!(
            m.items.iter().find(|i| i.name == "triage").unwrap().state,
            St::Available
        );
        // Loaded but explained by no file: shown as reported by the session.
        let gmail = get(K::McpServer, "claude.ai Gmail");
        assert_eq!(
            (gmail.scope, gmail.state, gmail.status.as_deref()),
            (CapabilityItemScope::Session, St::Loaded, Some("needs-auth"))
        );
        assert_eq!(
            get(K::Skill, "claude.ai-skill").scope,
            CapabilityItemScope::Session
        );
        // Built-in commands are counted, not listed.
        assert_eq!(m.other_commands, 3);
    }

    #[test]
    fn without_a_report_nothing_is_claimed() {
        let f = Fixture::new("unreported");
        full(&f);
        let d = f.read(true);
        let live = Live {
            reported: false,
            ..Default::default()
        };
        let m = merge(d.cands, Some(&live));
        assert!(m
            .items
            .iter()
            .all(|i| i.state != CapabilityItemState::Loaded
                && i.state != CapabilityItemState::NotLoaded));
        assert_eq!(m.other_commands, 0);
        // An older Claude Code with no `skills` field: a skill the session does not name stays "available", not "not loaded".
        let d = f.read(true);
        let old = Live {
            reported: true,
            skills: None,
            commands: vec!["help".into()],
            mcp: vec![],
            plugins: None,
        };
        let m = merge(d.cands, Some(&old));
        let ads = m.items.iter().find(|i| i.name == "ads").unwrap();
        assert_eq!(ads.state, CapabilityItemState::Available);
        let tools = m
            .items
            .iter()
            .find(|i| i.kind == CapabilityItemKind::Plugin && i.name == "tools")
            .unwrap();
        assert_eq!(tools.state, CapabilityItemState::Available);
    }

    #[test]
    fn the_answer_is_bounded() {
        let f = Fixture::new("bounded");
        let skills = f.home.join(".claude/skills");
        for i in 0..MAX_DIR_ENTRIES + 50 {
            skill(&skills, &format!("s{i:04}"), "x");
        }
        let plugins = f.home.join(".claude/plugins/cache/p/v");
        for i in 0..300 {
            skill(&plugins.join("skills"), &format!("p{i:04}"), "x");
        }
        write(
            &f.home.join(".claude/plugins/installed_plugins.json"),
            &format!(
                r#"{{"plugins":{{"big@m":[{{"scope":"user","installPath":"{}"}}]}}}}"#,
                plugins.display()
            ),
        );
        for i in 0..400 {
            write(&f.home.join(format!(".codex/prompts/c{i:03}.md")), "x");
        }
        let d = f.read(true);
        let m = merge(d.cands, None);
        assert!(
            m.items.len() <= MAX_ITEMS && m.truncated,
            "{}",
            m.items.len()
        );
        // Sorted: provider, kind, name.
        let claude_skills: Vec<&str> = m
            .items
            .iter()
            .filter(|i| {
                i.provider == CapabilityItemProvider::Claude && i.kind == CapabilityItemKind::Skill
            })
            .map(|i| i.name.as_str())
            .collect();
        let mut sorted = claude_skills.clone();
        sorted.sort_by_key(|n| n.to_lowercase());
        assert_eq!(claude_skills, sorted);
    }
}
