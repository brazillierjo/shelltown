//! Invented capabilities for demo mode: every kind, state and provider appears, with and without a live session. Nothing is
//! read from a disk.
use super::merge::{finish, provider_out};
use super::ProviderRead;
use shelltown_core::capabilities::capability_id;
use shelltown_core::protocol::*;

/// How a demo row is in the "session" view: fixed, or only known with a live session (`Available` without one).
enum DemoState {
    Fixed(CapabilityItemState),
    Live(CapabilityItemState),
}

/// `(transport, target, environment names, header names, status when live)` of a demo MCP server.
type DemoMcp = (
    CapabilityItemTransport,
    &'static str,
    &'static [&'static str],
    &'static [&'static str],
    Option<&'static str>,
);

/// `(provider, kind, name, description, scope, from, state, mcp)`.
type DemoRow = (
    CapabilityItemProvider,
    CapabilityItemKind,
    &'static str,
    &'static str,
    CapabilityItemScope,
    &'static str,
    DemoState,
    Option<DemoMcp>,
);

/// Invented capabilities for the demo: every kind, state and provider appears. Never read from a disk.
pub(super) fn demo_result(
    project_id: Option<String>,
    session_id: Option<String>,
    repo: Option<RepoConfig>,
    known: bool,
) -> CapabilitiesGetResult {
    use CapabilityItemKind::{Command, McpServer, Plugin, Skill};
    use CapabilityItemProvider::{Claude as C, Codex as X};
    use CapabilityItemScope::{Plugin as Pl, Project, User};
    use CapabilityItemState::{Available, Disabled, Loaded, NeedsApproval, NotLoaded};
    use CapabilityItemTransport::{Http, Stdio};
    use DemoState::{Fixed, Live};
    let rows: [DemoRow; 15] = [
        (
            C,
            Skill,
            "review-checklist",
            "Walk through the review checklist before opening a pull request.",
            User,
            ".claude/skills/review-checklist",
            Live(Loaded),
            None,
        ),
        (
            C,
            Skill,
            "release-notes",
            "Draft release notes from the merged pull requests.",
            User,
            ".claude/skills/release-notes",
            Live(NotLoaded),
            None,
        ),
        (
            C,
            Skill,
            "migrate-schema",
            "Steps the team follows to change the database schema.",
            Project,
            ".claude/skills/migrate-schema",
            Fixed(NeedsApproval),
            None,
        ),
        (
            C,
            Command,
            "standup",
            "Summarize what changed since yesterday.",
            User,
            ".claude/commands/standup.md",
            Live(Loaded),
            None,
        ),
        (
            C,
            Command,
            "deploy",
            "Deploy the current branch to the preview environment.",
            Project,
            ".claude/commands/deploy.md",
            Fixed(NeedsApproval),
            None,
        ),
        (
            C,
            Plugin,
            "atlas-tools",
            "",
            User,
            "plugins/atlas-tools@acme",
            Live(Loaded),
            None,
        ),
        (
            C,
            Skill,
            "atlas-tools:lint-fix",
            "Fix lint findings the way the team prefers.",
            Pl,
            "atlas-tools/skills/lint-fix",
            Live(Loaded),
            None,
        ),
        (
            C,
            Plugin,
            "old-helper",
            "",
            User,
            "plugins/old-helper@acme",
            Fixed(Disabled),
            None,
        ),
        (
            C,
            McpServer,
            "tracker",
            "",
            Project,
            ".mcp.json",
            Fixed(NeedsApproval),
            Some((
                Http,
                "https://tracker.example.com",
                &[],
                &["Authorization"],
                None,
            )),
        ),
        (
            C,
            McpServer,
            "docs",
            "",
            User,
            ".claude.json",
            Live(Loaded),
            Some((
                Stdio,
                "docs-server",
                &["DOCS_API_KEY", "DOCS_REGION"],
                &[],
                Some("connected"),
            )),
        ),
        (
            C,
            McpServer,
            "search",
            "",
            User,
            ".claude.json",
            Live(Loaded),
            Some((
                Http,
                "https://search.example.com",
                &[],
                &[],
                Some("needs-auth"),
            )),
        ),
        (
            X,
            Skill,
            "triage",
            "Sort incoming reports by impact.",
            User,
            ".codex/skills/triage",
            Fixed(Available),
            None,
        ),
        (
            X,
            Command,
            "summarize",
            "Summarize the open diff in five lines.",
            User,
            ".codex/prompts/summarize.md",
            Fixed(Available),
            None,
        ),
        (
            X,
            Plugin,
            "browser",
            "",
            User,
            ".codex/config.toml (browser@acme)",
            Fixed(Available),
            None,
        ),
        (
            X,
            McpServer,
            "database",
            "",
            User,
            ".codex/config.toml",
            Fixed(Available),
            Some((Stdio, "db-server", &["DB_URL"], &[], None)),
        ),
    ];
    let items = rows
        .into_iter()
        .map(
            |(provider, kind, name, description, scope, from, state, mcp)| CapabilityItem {
                id: capability_id(&["demo", name, from]),
                provider,
                kind,
                name: name.into(),
                description: Some(description)
                    .filter(|d| !d.is_empty())
                    .map(str::to_string),
                scope,
                from: from.into(),
                state: match state {
                    DemoState::Fixed(s) => s,
                    DemoState::Live(s) => {
                        if known {
                            s
                        } else {
                            Available
                        }
                    }
                },
                status: mcp.and_then(|m| m.4).filter(|_| known).map(str::to_string),
                transport: mcp.map(|m| m.0),
                target: mcp.map(|m| m.1.to_string()),
                env_names: mcp
                    .map(|m| m.2.iter().map(std::string::ToString::to_string).collect())
                    .unwrap_or_default(),
                header_names: mcp
                    .map(|m| m.3.iter().map(std::string::ToString::to_string).collect())
                    .unwrap_or_default(),
            },
        )
        .collect();
    let m = finish(items, if known { 38 } else { 0 });
    let present = ProviderRead {
        present: true,
        ..Default::default()
    };
    CapabilitiesGetResult {
        project_id,
        session_id,
        repo_state: repo,
        live: CapabilitiesGetResultLive {
            known,
            reason: (!known).then_some(CapabilitiesGetResultLiveReason::NoSession),
        },
        providers: vec![
            provider_out(CapabilityProviderProvider::Claude, present),
            provider_out(CapabilityProviderProvider::Codex, present),
        ],
        items: m.items,
        truncated: m.truncated,
        other_commands: m.other_commands,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn the_demo_shows_every_kind_and_state_and_nothing_real() {
        let known = demo_result(Some("prj_demo".into()), Some("ses_demo".into()), None, true);
        let unknown = demo_result(Some("prj_demo".into()), None, None, false);
        for r in [&known, &unknown] {
            let kinds: HashSet<_> = r.items.iter().map(|i| i.kind).collect();
            assert_eq!(kinds.len(), 4);
            for p in [
                CapabilityItemProvider::Claude,
                CapabilityItemProvider::Codex,
            ] {
                assert!(r.items.iter().any(|i| i.provider == p));
            }
            let json = serde_json::to_string(r).unwrap();
            assert!(!json.contains("/Users/") && !json.contains("SECRET"));
        }
        let states: HashSet<_> = known.items.iter().map(|i| i.state).collect();
        for s in [
            CapabilityItemState::Loaded,
            CapabilityItemState::NotLoaded,
            CapabilityItemState::Disabled,
            CapabilityItemState::NeedsApproval,
            CapabilityItemState::Available,
        ] {
            assert!(states.contains(&s), "{s:?}");
        }
        assert!(unknown
            .items
            .iter()
            .all(|i| i.state != CapabilityItemState::Loaded
                && i.state != CapabilityItemState::NotLoaded));
        assert!(
            !unknown.live.known
                && unknown.live.reason == Some(CapabilitiesGetResultLiveReason::NoSession)
        );
    }
}
