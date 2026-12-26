//! What a place declares: skills (`<skill>/SKILL.md` folders), commands (`.md` files) and MCP servers, with who declares
//! them and how their folders are confined. [`push`] is the one place a candidate is built, its texts cleaned and cut.
use super::safe_read::{contained_dir, list, walk_real, MAX_DIR_ENTRIES};
use super::{Cand, Declared};
use shelltown_core::capabilities::{
    capability_id, clean_name, parse_header, McpDecl, Transport, MAX_DESCRIPTION, MAX_HEAD_BYTES,
};
use shelltown_core::memory::clean_line;
use shelltown_core::protocol::*;
use shelltown_core::safeio::read_head;
use std::path::{Path, PathBuf};

/// Who declares it and what that implies; the same for every capability found in one place.
#[derive(Clone, Copy)]
pub(super) struct Place<'a> {
    pub(super) provider: CapabilityItemProvider,
    pub(super) scope: CapabilityItemScope,
    /// State of what is declared here before the live session is asked.
    pub(super) state: CapabilityItemState,
    /// Where a link may lead. Empty: no link is followed (a repository).
    pub(super) allowed: &'a [PathBuf],
    /// Plugin name, for the names a live session gives.
    pub(super) plugin: Option<&'a str>,
}

/// What a source holds.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum What {
    Skills,
    /// Skills, and the `.system` folder of Codex.
    SkillsAndSystem,
    Commands,
}

/// A folder to list: its path below the base, and its name in `from` (relative to the home folder, the repository or the plugin).
pub(super) struct Source<'a> {
    pub(super) what: What,
    pub(super) parts: &'a [&'a str],
    pub(super) from: &'a str,
}

/// How a source folder is confined.
#[derive(Clone, Copy)]
pub(super) enum Confine {
    /// Each component must be a real folder (a repository).
    NoLinks,
    /// Links are followed if they stay in `Place.allowed`.
    Roots,
}

/// What was found, as the walkers saw it: raw strings, cleaned in [`push`].
pub(super) struct Found<'a> {
    pub(super) kind: CapabilityItemKind,
    pub(super) name: String,
    pub(super) description: Option<String>,
    pub(super) from: String,
    /// Names a live session would call it.
    pub(super) keys: Vec<String>,
    pub(super) mcp: Option<&'a McpDecl>,
}

/// The one place a candidate is built: every shown text is neutralized, masked and cut here.
pub(super) fn push(acc: &mut Declared, p: &Place, f: Found) {
    let name = clean_name(&f.name);
    if name.is_empty() {
        return;
    }
    let from = clean_line(&f.from, 160);
    let mut keys: Vec<String> = f
        .keys
        .iter()
        .map(|k| clean_name(k))
        .filter(|k| !k.is_empty())
        .collect();
    if let Some(plugin) = p.plugin {
        let prefixed: Vec<String> = keys
            .iter()
            .map(|k| match f.kind {
                CapabilityItemKind::McpServer => format!("plugin:{plugin}:{k}"),
                _ => format!("{plugin}:{k}"),
            })
            .collect();
        keys.extend(prefixed);
    }
    let provider = if p.provider == CapabilityItemProvider::Claude {
        "claude"
    } else {
        "codex"
    };
    let id = capability_id(&[
        provider,
        &format!("{:?}", f.kind),
        &format!("{:?}", p.scope),
        &from,
        &name,
    ]);
    let state = if f.mcp.is_some_and(|m| m.disabled) {
        CapabilityItemState::Disabled
    } else {
        p.state
    };
    acc.cands.push(Cand {
        item: CapabilityItem {
            id,
            provider: p.provider,
            kind: f.kind,
            name,
            description: f
                .description
                .map(|d| clean_line(&d, MAX_DESCRIPTION))
                .filter(|d| !d.is_empty()),
            scope: p.scope,
            from,
            state,
            status: None,
            transport: f.mcp.map(|m| match m.transport {
                Transport::Stdio => CapabilityItemTransport::Stdio,
                Transport::Http => CapabilityItemTransport::Http,
                Transport::Sse => CapabilityItemTransport::Sse,
                Transport::Unknown => CapabilityItemTransport::Unknown,
            }),
            target: f.mcp.and_then(|m| m.target.clone()),
            env_names: f.mcp.map(|m| m.env_names.clone()).unwrap_or_default(),
            header_names: f.mcp.map(|m| m.header_names.clone()).unwrap_or_default(),
        },
        keys,
    });
}

/// A name that is safe as the folder name of a skill: the header may rename it, but only to something a command line accepts.
fn plain_name(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | ':' | '.'))
}

/// Skills: `<dir>/<skill>/SKILL.md`. A folder that is a link is read only when it leads inside `p.allowed`.
fn read_skills(
    dir: &Path,
    p: &Place,
    from: &str,
    with_system: bool,
    acc: &mut Declared,
    skipped: &mut u64,
) {
    let Some(entries) = list(dir) else { return };
    for e in entries {
        let folder = if e.is_dir {
            e.path.clone()
        } else if e.is_link {
            match contained_dir(&e.path, p.allowed) {
                Some(real) => real,
                None => {
                    *skipped += 1;
                    continue;
                }
            }
        } else {
            continue;
        };
        if e.name.starts_with('.') {
            // Codex keeps its own skills in `.system/`.
            if with_system && e.name == ".system" {
                read_skills(&folder, p, &format!("{from}/.system"), false, acc, skipped);
            }
            continue;
        }
        let Some(head) = read_head(&folder.join("SKILL.md"), MAX_HEAD_BYTES) else {
            continue;
        };
        let header = parse_header(&head);
        let name = match header.name {
            Some(n) if plain_name(&n) => n,
            _ => e.name.clone(),
        };
        let mut keys = vec![name.clone()];
        if e.name != name {
            keys.push(e.name.clone());
        }
        let found = Found {
            kind: CapabilityItemKind::Skill,
            name,
            description: header.description,
            from: format!("{from}/{}", e.name),
            keys,
            mcp: None,
        };
        push(acc, p, found);
    }
}

/// Commands: `<dir>/<name>.md`, and `<dir>/<group>/<name>.md` named `group:name`.
fn read_commands(dir: &Path, p: &Place, from: &str, acc: &mut Declared, skipped: &mut u64) {
    let Some(entries) = list(dir) else { return };
    let mut files = 0usize;
    let command = |path: &Path, name: String, from: String, acc: &mut Declared| {
        let Some(head) = read_head(path, MAX_HEAD_BYTES) else {
            return;
        };
        let header = parse_header(&head);
        push(
            acc,
            p,
            Found {
                kind: CapabilityItemKind::Command,
                name: name.clone(),
                description: header.description,
                from,
                keys: vec![name],
                mcp: None,
            },
        );
    };
    for e in entries {
        if e.name.starts_with('.') {
            continue;
        }
        if e.is_dir {
            for f in list(&e.path).into_iter().flatten() {
                if f.is_file && f.name.ends_with(".md") && files < MAX_DIR_ENTRIES {
                    files += 1;
                    let stem = f.name.trim_end_matches(".md");
                    command(
                        &f.path,
                        format!("{}:{stem}", e.name),
                        format!("{from}/{}/{}", e.name, f.name),
                        acc,
                    );
                }
            }
        } else if e.is_file && e.name.ends_with(".md") && files < MAX_DIR_ENTRIES {
            files += 1;
            command(
                &e.path,
                e.name.trim_end_matches(".md").to_string(),
                format!("{from}/{}", e.name),
                acc,
            );
        } else if e.is_link {
            *skipped += 1;
        }
    }
}

/// Lists the source folders below `base`, each confined first.
pub(super) fn read_sources(
    base: &Path,
    confine: Confine,
    sources: &[Source],
    p: &Place,
    acc: &mut Declared,
    skipped: &mut u64,
) {
    for s in sources {
        let dir = match confine {
            Confine::NoLinks => walk_real(base, s.parts, false),
            Confine::Roots => contained_dir(
                &s.parts
                    .iter()
                    .fold(base.to_path_buf(), |b, part| b.join(part)),
                p.allowed,
            ),
        };
        let Some(dir) = dir else { continue };
        match s.what {
            What::Skills => read_skills(&dir, p, s.from, false, acc, skipped),
            What::SkillsAndSystem => read_skills(&dir, p, s.from, true, acc, skipped),
            What::Commands => read_commands(&dir, p, s.from, acc, skipped),
        }
    }
}

pub(super) fn push_mcp(acc: &mut Declared, p: &Place, servers: Vec<McpDecl>, from: &str) {
    for m in servers {
        push(
            acc,
            p,
            Found {
                kind: CapabilityItemKind::McpServer,
                name: m.name.clone(),
                description: None,
                from: from.to_string(),
                keys: vec![m.name.clone()],
                mcp: Some(&m),
            },
        );
    }
}
