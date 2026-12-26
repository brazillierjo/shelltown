//! The invented memories of demo mode, varied from one room to the next. Never read from a disk.
use super::claude::external_ref;
use super::empty;
use shelltown_core::memory::memory_id;
use shelltown_core::protocol::*;

/// Invented memories for the demo: a few per provider and per type, one written minutes ago. Never read from a disk.
pub(super) fn demo_providers(seed: u64, now: u64) -> Vec<MemoryProvider> {
    use std::fmt::Write as _;
    const MIN: u64 = 60_000;
    const DAY: u64 = 24 * 60 * MIN;
    let claude: [(&str, &str, MemoryEntryType, &str, u64); 5] = [
        ("tests-before-push", "Run the full suite before every push", MemoryEntryType::Feedback, "Run the full test suite before every push.\n\nWhy: a regression slipped through review last month.\nHow to apply: never skip the pre-push hook.", 5 * MIN),
        ("reviewer-profile", "Reviewer prefers short pull requests", MemoryEntryType::User, "The reviewer reads on a phone between meetings.\nKeep pull requests small, one topic each, with a two-line summary.", 2 * DAY),
        ("release-freeze", "Release freeze starts on the 20th", MemoryEntryType::Project, "Code freeze for the November release starts on the 20th.\nOnly fixes land after that date.", 6 * DAY),
        ("design-tokens", "Where the design tokens live", MemoryEntryType::Reference, "Colors and spacing are defined once in the tokens file.\nThe style guide page lists every token with its use.", 11 * DAY),
        ("naming", "Names stay in English", MemoryEntryType::Feedback, "Identifiers and commit messages are written in English.\nDocumentation follows the language of the file.", 20 * DAY),
    ];
    let codex: [(&str, &str, &str, u64); 3] = [
        ("cache-invalidation", "The cache is emptied on every schema change", "The cache is emptied on every schema change.\nAdd the schema version to the key name so old entries never match.", 3 * DAY),
        ("flaky-timeout", "The slow test needs a longer timeout", "One integration test is slow on a cold start.\nGive it a 30 second timeout instead of retrying it.", 9 * DAY),
        ("release-script", "How the release script is run", "The release script is run from a clean tree.\nIt tags, builds and prints the checksum.", 15 * DAY),
    ];
    // Three to five for Claude (the first three cover user, feedback and project), one to three for Codex: the cabinets of the
    // rooms do not all show the same number.
    let keep_c = 3 + (seed % 3) as usize;
    let keep_x = 1 + ((seed >> 3) % 3) as usize;
    let mut entries: Vec<MemoryEntry> = claude
        .iter()
        .take(keep_c)
        .map(|(title, summary, kind, text, age)| MemoryEntry {
            id: memory_id("claude", &format!("demo\n{seed}\n{title}")),
            provider: MemoryEntryProvider::Claude,
            title: (*title).into(),
            summary: (*summary).into(),
            type_: Some(*kind),
            text: (*text).into(),
            truncated: false,
            modified_at: now.saturating_sub(*age),
            origin: MemoryEntryOrigin {
                kind: MemoryEntryOriginKind::ClaudeFile,
                label: ".".into(),
                path: Some(external_ref(&format!("{title}.md"))),
                thread_id: None,
            },
        })
        .collect();
    entries.sort_by_key(|e| std::cmp::Reverse(e.modified_at));
    let mut cx: Vec<MemoryEntry> = codex
        .iter()
        .take(keep_x)
        .map(|(title, summary, text, age)| MemoryEntry {
            id: memory_id("codex", &format!("demo\n{seed}\n{title}")),
            provider: MemoryEntryProvider::Codex,
            title: (*title).into(),
            summary: (*summary).into(),
            type_: None,
            text: (*text).into(),
            truncated: false,
            modified_at: now.saturating_sub(*age),
            origin: MemoryEntryOrigin {
                kind: MemoryEntryOriginKind::CodexThread,
                label: "Fix the cache".into(),
                path: None,
                thread_id: Some(format!("demo-thread-{title}")),
            },
        })
        .collect();
    cx.sort_by_key(|e| std::cmp::Reverse(e.modified_at));
    let index_text = entries.iter().fold(String::new(), |mut out, e| {
        let _ = writeln!(out, "- [{}]({}.md): {}", e.title, e.title, e.summary);
        out
    });
    let mut c = empty(MemoryProviderProvider::Claude, MemoryProviderStatus::Ok);
    c.indexes = vec![MemoryIndex {
        label: ".".into(),
        text: index_text,
        truncated: false,
        modified_at: entries.first().map_or(now, |e| e.modified_at),
    }];
    c.entries = entries;
    let mut x = empty(MemoryProviderProvider::Codex, MemoryProviderStatus::Ok);
    x.entries = cx;
    vec![c, x]
}

/// The counter of a room from its memories.
pub(super) fn summary_of(project_id: &str, providers: &[MemoryProvider]) -> Option<MemorySummary> {
    let count: u64 = providers.iter().map(|p| p.entries.len() as u64).sum();
    let latest = providers
        .iter()
        .flat_map(|p| p.entries.iter().map(|e| e.modified_at))
        .max();
    (count > 0).then(|| MemorySummary {
        project_id: project_id.to_string(),
        count,
        latest_at: latest,
    })
}

/// A small number from a project id, to vary the demo memories from one room to the next.
pub(super) fn demo_seed(project_id: &str) -> u64 {
    project_id
        .bytes()
        .fold(7u64, |h, b| h.wrapping_mul(31).wrapping_add(u64::from(b)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn demo_memories_cover_providers_and_types_and_one_is_recent() {
        let now = 1_794_000_000_000;
        let p = demo_providers(3, now);
        assert_eq!(p.len(), 2);
        assert_eq!(p[0].provider, MemoryProviderProvider::Claude);
        let types: HashSet<_> = p[0].entries.iter().filter_map(|e| e.type_).collect();
        assert!(
            types.contains(&MemoryEntryType::User)
                && types.contains(&MemoryEntryType::Feedback)
                && types.contains(&MemoryEntryType::Project)
        );
        assert!(
            p[0].entries
                .iter()
                .any(|e| now - e.modified_at < 10 * 60_000),
            "one memory is recent"
        );
        assert!(p[1].entries.iter().all(|e| e.type_.is_none()));
        assert!(!p[0].indexes[0].text.is_empty());
        assert!(summary_of("prj", &p).unwrap().count >= 4);
    }
}
