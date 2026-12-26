//! A short cache of what is declared: a read is reused for a few seconds while the files and folders it came from keep their
//! modification time and size. The stamps are shared with the project knowledge's own cache.
use super::{read_declared, Declared, ReadCtx};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// How long a read stays valid while the files it came from have not changed.
pub(crate) const CACHE_MS: u64 = 5_000;

/// `(modified, length)` of a file or folder, `None` if absent.
pub(crate) type Stamp = Option<(u64, u64)>;

pub(crate) fn stamp(path: &Path) -> Stamp {
    use std::os::unix::fs::MetadataExt;
    let m = std::fs::symlink_metadata(path).ok()?;
    Some((
        (m.mtime() as u64)
            .wrapping_mul(1_000_000_000)
            .wrapping_add(m.mtime_nsec() as u64),
        m.len(),
    ))
}

pub(super) struct CacheEntry {
    ctx_key: String,
    at: u64,
    stamps: Vec<Stamp>,
    declared: Declared,
}

/// One entry: the panel asks again on every opening and refresh, and the files it reads change rarely.
#[derive(Default)]
pub(crate) struct CapsState {
    pub(super) cache: Arc<Mutex<Option<CacheEntry>>>,
}

/// The files whose change makes a cached read stale: the configuration files and the folders that list skills and commands.
fn watched(ctx: &ReadCtx) -> Vec<PathBuf> {
    let mut v = vec![
        ctx.claude_json.clone(),
        ctx.claude_home.join("settings.json"),
        ctx.claude_home
            .join("plugins")
            .join("installed_plugins.json"),
        ctx.claude_home.join("skills"),
        ctx.claude_home.join("commands"),
        ctx.codex_dir.join("config.toml"),
        ctx.codex_dir.join("skills"),
        ctx.codex_dir.join("prompts"),
    ];
    if let Some(root) = &ctx.root {
        v.extend(
            [
                ".mcp.json",
                ".claude/settings.json",
                ".claude/settings.local.json",
                ".codex/config.toml",
                ".claude/skills",
                ".claude/commands",
                ".agents/skills",
            ]
            .map(|p| root.join(p)),
        );
    }
    v
}

pub(super) fn read_cached(cache: &Mutex<Option<CacheEntry>>, ctx: &ReadCtx) -> Declared {
    let key = format!("{ctx:?}");
    let stamps: Vec<Stamp> = watched(ctx).iter().map(|p| stamp(p)).collect();
    let now = crate::util::now_ms();
    if let Ok(guard) = cache.lock() {
        if let Some(e) = guard.as_ref() {
            if e.ctx_key == key && e.stamps == stamps && now.saturating_sub(e.at) < CACHE_MS {
                return e.declared.clone();
            }
        }
    }
    let declared = read_declared(ctx);
    if let Ok(mut guard) = cache.lock() {
        *guard = Some(CacheEntry {
            ctx_key: key,
            at: now,
            stamps,
            declared: declared.clone(),
        });
    }
    declared
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capabilities::tests::{skill, write, Fixture};

    #[test]
    fn a_read_is_reused_until_a_watched_file_changes() {
        let f = Fixture::new("cache");
        skill(&f.home.join(".claude/skills"), "first", "One.");
        let cache = Mutex::new(None);
        let ctx = f.ctx(true);
        let names = |d: &Declared| {
            d.cands
                .iter()
                .map(|c| c.item.name.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(names(&read_cached(&cache, &ctx)), vec!["first"]);
        // A change inside a skill is not watched (within the delay it is not seen); a new skill changes its folder and is.
        write(
            &f.home.join(".claude/skills/first/SKILL.md"),
            "---\nname: first\ndescription: Two.\n---\n",
        );
        assert_eq!(
            read_cached(&cache, &ctx).cands[0]
                .item
                .description
                .as_deref(),
            Some("One.")
        );
        skill(&f.home.join(".claude/skills"), "second", "Two.");
        assert_eq!(names(&read_cached(&cache, &ctx)), vec!["first", "second"]);
        // Another place to read is another entry.
        let other = ReadCtx {
            root: Some(f.repo.clone()),
            ..ctx.clone()
        };
        assert_eq!(names(&read_cached(&cache, &other)).len(), 2);
    }
}
