//! The invented project of demo mode: its notes, and instruction files covering every kind, scope and state, with their
//! text. Nothing is read from a disk.
use super::files::{Files, Rec};
use crate::util::now_ms;
use shelltown_core::knowledge::{Agents, Doc, Item, Kind};
use shelltown_core::protocol::{
    KnowledgeFileAgents, KnowledgeFileKind, KnowledgeFileScope, KnowledgeFileState,
};

/// The invented notes: instructions and references, one for Claude Code only, one switched off.
pub(super) fn demo_doc(now: u64) -> Doc {
    let item = |id: &str, kind, title: &str, text: &str, agents, enabled, days: u64| Item {
        id: format!("knw_demo{id}"),
        kind,
        title: title.to_string(),
        text: text.to_string(),
        enabled,
        agents,
        redactions: 0,
        created_at: now.saturating_sub(days * 86_400_000),
        updated_at: now.saturating_sub(days * 86_400_000),
    };
    Doc {
        v: 1,
        rev: 3,
        items: vec![
            item("0001", Kind::Instructions, "House rules", "Answer in plain language. Prefer small commits, and say what was not tested.", Agents::Both, true, 5),
            item("0002", Kind::Reference, "Launch checklist", "# Launch checklist\n\n1. Freeze the schema.\n2. Run the full suite.\n3. Update the changelog.\n4. Tell support what changes.", Agents::Both, true, 3),
            item("0003", Kind::Reference, "Brand voice", "Warm, direct, no jargon. Say \"you\", not \"the user\".", Agents::Claude, true, 2),
            item("0004", Kind::Reference, "Old pricing notes", "Superseded by the new plans. Kept for the history.", Agents::Both, false, 1),
        ],
    }
}

/// Invented instruction files covering every kind, scope and state. Nothing is read from disk.
pub(super) fn demo_files() -> Files {
    use KnowledgeFileAgents::{Claude, Codex};
    use KnowledgeFileKind::{Instructions, Local, Rules};
    use KnowledgeFileScope::{Import, Nested, Project, User};
    use KnowledgeFileState as S;
    let now = now_ms();
    #[allow(clippy::type_complexity)]
    let rows: [(
        KnowledgeFileScope,
        KnowledgeFileKind,
        &[KnowledgeFileAgents],
        &str,
        Option<&str>,
        S,
        Option<u64>,
    ); 13] = [
        (
            User,
            Instructions,
            &[Claude],
            ".claude/CLAUDE.md",
            None,
            S::Read,
            Some(640),
        ),
        (
            User,
            Instructions,
            &[Codex],
            ".codex/AGENTS.md",
            None,
            S::Read,
            Some(410),
        ),
        (
            Project,
            Instructions,
            &[Claude],
            "CLAUDE.md",
            None,
            S::NeedsApproval,
            Some(1_840),
        ),
        (
            Project,
            Local,
            &[Claude],
            "CLAUDE.local.md",
            None,
            S::NeedsApproval,
            Some(212),
        ),
        (
            Project,
            Instructions,
            &[Codex, Claude],
            "AGENTS.md",
            Some("CLAUDE.md"),
            S::NeedsApproval,
            Some(920),
        ),
        (
            Project,
            Rules,
            &[Claude],
            ".claude/rules/testing.md",
            None,
            S::NeedsApproval,
            Some(530),
        ),
        (
            Nested,
            Instructions,
            &[Claude],
            "web/CLAUDE.md",
            None,
            S::NeedsApproval,
            Some(760),
        ),
        (
            Nested,
            Instructions,
            &[Codex],
            "engine/AGENTS.md",
            None,
            S::OnDemand,
            Some(380),
        ),
        (
            Import,
            Instructions,
            &[Claude],
            "docs/style.md",
            Some("CLAUDE.md"),
            S::NeedsApproval,
            Some(2_100),
        ),
        (
            Import,
            Instructions,
            &[Claude],
            "docs/glossary.md",
            Some("CLAUDE.md"),
            S::Missing,
            None,
        ),
        (
            Import,
            Instructions,
            &[Claude],
            "…/other/secrets.md",
            Some("CLAUDE.md"),
            S::Outside,
            None,
        ),
        (
            Import,
            Instructions,
            &[Claude],
            "docs/huge.md",
            Some("CLAUDE.md"),
            S::TooLarge,
            Some(900_000),
        ),
        (
            Import,
            Instructions,
            &[Claude],
            "docs/linked.md",
            Some("CLAUDE.md"),
            S::LinkRefused,
            None,
        ),
    ];
    let recs = rows
        .iter()
        .enumerate()
        .map(|(i, (scope, kind, agents, from, by, state, bytes))| {
            let mut rec = Rec::new(*scope, *kind, agents, (*from).to_string(), *state);
            rec.imported_by = by.map(str::to_string);
            rec.bytes = *bytes;
            rec.modified = (*bytes)
                .filter(|_| *state != S::TooLarge)
                .map(|_| now.saturating_sub((i as u64 + 1) * 3_600_000));
            rec.invented = true;
            rec
        })
        .collect();
    Files {
        recs,
        truncated: false,
    }
}

/// Invented text of the demo's instruction files.
pub(super) fn demo_file_text(rec: &Rec) -> String {
    format!(
        "# {}\n\nThis is an invented file of the demo project.\n\n- Run the tests before every push.\n- Keep the changelog up to date.\n- Ask before touching `{}`.\n",
        rec.name, rec.from
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn the_demo_covers_every_state_and_invents_everything() {
        let f = demo_files();
        let states: HashSet<_> = f.recs.iter().map(|r| r.state).collect();
        for s in [
            KnowledgeFileState::Read,
            KnowledgeFileState::OnDemand,
            KnowledgeFileState::NeedsApproval,
            KnowledgeFileState::Missing,
            KnowledgeFileState::TooLarge,
            KnowledgeFileState::Outside,
            KnowledgeFileState::LinkRefused,
        ] {
            assert!(states.contains(&s), "{s:?}");
        }
        let ids: HashSet<String> = f.recs.iter().map(Rec::id).collect();
        assert_eq!(ids.len(), f.recs.len(), "ids are unique");
        let doc = demo_doc(1_000_000_000_000);
        assert!(doc.items.iter().any(|i| !i.enabled));
        assert!(doc.items.iter().any(|i| i.agents == Agents::Claude));
    }
}
