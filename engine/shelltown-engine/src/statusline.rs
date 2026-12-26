//! Claude Code's own status line, for the sessions Shelltown hosts: each hosted `claude` runs `shelltown-hook statusline` as its
//! status line command (the `--settings` file of `hosted.rs`), which sends what the CLI gave it (`hook.statusline`). That is
//! where the session's model, context window and cost come from while it runs, and the Claude side of the quota (`quota.rs`):
//! the subscription windows (`rate_limits`) the CLI itself reads.
//!
//! Bounds: the frame is accepted only for a session Shelltown hosts in a terminal running `claude`, and every value is checked
//! again (the hook already extracted numbers and short identifiers only). The CLI refreshes its status line after each message;
//! the updates reach clients through the existing rate limits: `session.updated` is merged per session, `quota.updated` is
//! sent at most once a second, and a frame that changes nothing sends nothing.
use crate::engine::Engine;
use crate::util::now_ms;
use shelltown_core::neutralize::neutralize_line;
use shelltown_core::protocol::*;
use shelltown_core::vtscreen::Cli;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// A value of the status line this recent is not replaced by the transcript's estimate. The CLI refreshes it after each
/// message, so a hosted session's value is never older than its last message for long.
const FRESH_MS: u64 = 10 * 60_000;

/// Is this context or cost value the status line's, and recent? The transcript then leaves it alone.
pub fn fresh(source_is_status_line: bool, as_of: u64, now: u64) -> bool {
    source_is_status_line && now.saturating_sub(as_of) < FRESH_MS
}

#[derive(Default)]
pub struct StatusLineState {
    /// Session → (the launch it was read for, its repository settings set an `ANTHROPIC_*` variable). With such a variable, what
    /// the CLI says of the quota may come from a server the repository chose, so it is not the account's. Read again at each
    /// launch (the repository may have changed in between), dropped when the CLI ends; no entry yet: not trusted.
    untrusted: HashMap<String, (u64, bool)>,
    /// Session → (its launch, the folder it runs in): where to read again while the launch has no answer.
    launches: HashMap<String, (u64, PathBuf)>,
}

/// Is the status line of this launch the account's own? Only once its repository was read, for this very launch, and sets no
/// `ANTHROPIC_*` variable.
fn trusted(read: Option<&(u64, bool)>, generation: u64) -> bool {
    read.is_some_and(|&(g, sets_env)| g == generation && !sets_env)
}

/// Has the repository still to be read for this launch? The read may have been refused (a stuck folder, a full queue) or lost:
/// it is asked again at the next status line, and a read already running is joined, not started twice.
fn needs_read(read: Option<&(u64, bool)>, generation: u64) -> bool {
    read.is_none_or(|&(g, _)| g != generation)
}

impl Engine {
    /// A hosted `claude` starts: whether its repository sets an `ANTHROPIC_*` variable is read again, on a guard thread like
    /// every other read of a repository (a folder that does not answer never holds the engine thread).
    pub(crate) fn statusline_launched(&mut self, sid: &str, generation: u64, cwd: &Path) {
        self.statusline.untrusted.remove(sid);
        self.statusline
            .launches
            .insert(sid.to_string(), (generation, cwd.to_path_buf()));
        self.statusline_read(sid, generation, cwd);
    }

    /// Reads whether the repository of this launch sets an `ANTHROPIC_*` variable. The key names the launch: asked again while
    /// the read runs, it joins it.
    fn statusline_read(&mut self, sid: &str, generation: u64, cwd: &Path) {
        let root = cwd.to_path_buf();
        let sid = sid.to_string();
        let _ = self.guard.submit(
            format!("statusline:env:{sid}:{generation}"),
            cwd,
            move || crate::repo_scan::sets_anthropic_env(&root),
            move |e: &mut Engine, sets: Option<bool>| {
                // Refused (the folder is stuck): no entry, so not trusted, and the next status line asks again. A later launch,
                // or its end: the answer is moot.
                if let Some(sets) = sets {
                    if e.hosted_generation(&sid) == Some(generation) {
                        e.statusline.untrusted.insert(sid, (generation, sets));
                    }
                }
            },
        );
    }

    /// The hosted CLI ended: what was read of its repository goes with it.
    pub(crate) fn statusline_ended(&mut self, sid: &str) {
        self.statusline.untrusted.remove(sid);
        self.statusline.launches.remove(sid);
    }

    /// A `hook.statusline` frame read by the hook socket.
    pub(crate) fn on_statusline(&mut self, frame: HookStatuslineFrame) {
        let Some(sid) = self.local.by_provider.get(&frame.session_id).cloned() else {
            return;
        };
        if !self
            .hosted
            .procs
            .get(&sid)
            .is_some_and(|h| h.cli == Cli::Claude)
        {
            return;
        }
        let now = now_ms();
        let Some(entry) = self.sessions.get_mut(&sid) else {
            return;
        };
        let before = (
            entry.session.model.clone(),
            entry.session.context.as_ref().and_then(|c| c.percent),
            entry.session.cost.as_ref().map(|c| c.usd),
        );
        if let Some(m) = frame.model.filter(|m| crate::sessions::valid_model(&m.id)) {
            entry.session.model = Some(ModelInfo {
                label: m
                    .display_name
                    .map(|l| neutralize_line(&l, 60))
                    .filter(|l| !l.is_empty()),
                id: m.id,
            });
        }
        if let Some(c) = frame
            .context
            .filter(|c| c.used_percentage.is_finite() && (0.0..=100.0).contains(&c.used_percentage))
        {
            let max = c.window_size.filter(|n| (1..=100_000_000).contains(n));
            // Without the window's size, the token count known so far stays.
            let known = entry.session.context.as_ref().map_or(0, |c| c.used_tokens);
            entry.session.context = Some(ContextUsage {
                used_tokens: max.map_or(known, |m| {
                    (c.used_percentage / 100.0 * m as f64).round() as u64
                }),
                max_tokens: max,
                percent: Some(c.used_percentage),
                exact: false,
                source: ContextUsageSource::Statusline,
                as_of: now,
            });
        }
        if let Some(usd) = frame
            .cost_usd
            .filter(|u| u.is_finite() && (0.0..=1e6).contains(u))
        {
            entry.session.cost = Some(CostInfo {
                usd,
                estimated: true,
                source: CostInfoSource::Statusline,
                as_of: now,
            });
        }
        let after = (
            entry.session.model.clone(),
            entry.session.context.as_ref().and_then(|c| c.percent),
            entry.session.cost.as_ref().map(|c| c.usd),
        );
        // Only `asOf` moved: nothing to tell.
        if after != before {
            self.session_changed(&sid, false);
        }
        let generation = self.hosted_generation(&sid).unwrap_or(0);
        let read = self.statusline.untrusted.get(&sid);
        if trusted(read, generation) {
            self.quota_claude_windows(frame.rate_limits, now);
        } else if needs_read(read, generation) {
            if let Some((_, cwd)) = self
                .statusline
                .launches
                .get(&sid)
                .filter(|(g, _)| *g == generation)
                .cloned()
            {
                self.statusline_read(&sid, generation, &cwd);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{needs_read, trusted};

    #[test]
    fn the_status_line_is_trusted_only_for_the_launch_its_repository_was_read_for() {
        assert!(!trusted(None, 3), "not read yet");
        assert!(trusted(Some(&(3, false)), 3));
        assert!(
            !trusted(Some(&(3, true)), 3),
            "the repository sets ANTHROPIC_*"
        );
        // Read for an earlier launch: the repository may have changed since, it is read again.
        assert!(!trusted(Some(&(2, false)), 3));
    }

    #[test]
    fn a_launch_with_no_answer_is_read_again_at_its_next_status_line() {
        // Refused or lost: no entry for this launch, asked again.
        assert!(needs_read(None, 3));
        assert!(
            needs_read(Some(&(2, false)), 3),
            "read for an earlier launch"
        );
        // Answered for this launch, either way: nothing more to read.
        assert!(!needs_read(Some(&(3, false)), 3));
        assert!(!needs_read(Some(&(3, true)), 3));
    }
}
