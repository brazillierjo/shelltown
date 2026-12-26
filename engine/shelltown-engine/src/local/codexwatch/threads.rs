//! Each thread a pass read, applied to its Shelltown session: created as an observed session (or straight into the
//! archives), hidden or shown again by the visibility rule, titled, its state followed (turn, tool, approval asked), and
//! filed into the archives or brought back from them. A `codex exec` run, which Codex never lists, is filed once over.
use super::scan::Seen;
use super::{codex_observed_capabilities, TICK_WORKING_MS};
use crate::engine::{Engine, SessionEntry};
use crate::local::place::Placement;
use crate::util::log;
use serde_json::Map;
use shelltown_core::codexlog::{self, End, Phase, RolloutState};
use shelltown_core::derive::{Facts, Signal, TurnEvidence};
use shelltown_core::desktop::clean_title;
use shelltown_core::ids::random_hex;
use shelltown_core::protocol::*;
use shelltown_core::visibility::{self, Verdict};
use std::collections::HashMap;

/// Observed threads on stage past which a new one at rest stays off it (one that works always comes on).
const NEW_SHOWN_MAX: usize = 150;

/// The state that Shelltown shows for an observed thread.
fn observed_facts(st: &RolloutState, now: u64) -> Facts {
    let started = st.turn_started_ms.unwrap_or(now);
    let adapter = StateSource::Adapter;
    match st.phase(now) {
        Phase::Working { tool } => {
            let mut f = Facts::new();
            f.apply(&Signal::TurnStarted { source: adapter }, started);
            if let Some(name) = tool {
                let at = st
                    .open_calls
                    .values()
                    .map(|c| c.at)
                    .max()
                    .unwrap_or(started);
                f.apply(
                    &Signal::ToolOpened {
                        source: adapter,
                        id: name.clone(),
                        name,
                        started_at: at,
                        summary: None,
                        tool_use_id: None,
                    },
                    at,
                );
            }
            f
        }
        Phase::Resting { ended: Some(how) } => {
            let (_, at) = st.last_end.unwrap_or((how, started));
            let mut f = Facts::new();
            f.apply(&Signal::TurnStarted { source: adapter }, started.min(at));
            let end = match how {
                End::Completed => Signal::TurnEnded {
                    source: adapter,
                    evidence: TurnEvidence::TurnDuration,
                },
                End::Aborted => Signal::Interrupted { source: adapter },
                End::Failed => Signal::ApiError { source: adapter },
            };
            f.apply(&end, at);
            f
        }
        Phase::Resting { ended: None } | Phase::Silent => Facts::history_only(st.last_event_ms),
    }
}

fn entry_of(meta: &codexlog::Meta) -> ProviderRefEntry {
    if is_exec(meta) {
        ProviderRefEntry::Print
    } else {
        ProviderRefEntry::Interactive
    }
}

/// A `codex exec` run: Codex never lists it (its thread list keeps to interactive threads), so it cannot be archived there.
pub(super) fn is_exec(meta: &codexlog::Meta) -> bool {
    meta.source.as_deref() == Some("exec")
}

/// A `codex exec` run whose turn never ended and that has written nothing for this long is taken for gone (killed outright, the
/// Mac switched off): six times the longest silence the display already allows a tool (`STALE_TOOL_MS`), since a live run can
/// stay quiet through a long build. Filing such a run is undone by its next write anyway.
const EXEC_GONE_MS: u64 = 6 * codexlog::STALE_TOOL_MS;

/// A `codex exec` run that is over: `codex exec` runs one turn and exits, so a turn that ended (completed, failed, or
/// interrupted: Codex writes `turn_aborted` on Ctrl-C) means its process is gone. A turn still open is a live run however quiet
/// it is (`Phase::Silent` is only what the display says), unless nothing was written for `EXEC_GONE_MS`. No turn yet is a run
/// starting, unless nothing was written for as long as a quiet turn.
fn exec_run_over(st: &RolloutState, now: u64) -> bool {
    let quiet = now.saturating_sub(st.last_event_ms.unwrap_or(0));
    st.meta.as_ref().is_some_and(is_exec)
        && match st.phase(now) {
            Phase::Working { .. } => false,
            Phase::Resting { ended: Some(_) } => true,
            Phase::Silent => quiet > EXEC_GONE_MS,
            Phase::Resting { ended: None } => quiet > codexlog::STALE_TURN_MS,
        }
}

/// Where the store keeps the filed state Shelltown last applied to a `codex exec` run (`applied_archived`): Codex never archives
/// such a run, so that state is Shelltown's own and must outlive a restart. A run filed once and brought back by hand stays
/// in the office at the next start; one back in the office because it worked again is filed again once it is over.
fn exec_filed_key(thread: &str) -> String {
    format!("codex.exec_filed.{thread}")
}

impl Engine {
    pub(super) fn codex_session_of(&mut self, thread: &str) -> Option<String> {
        if let Some(id) = self.local.by_provider.get(thread).cloned() {
            return Some(id);
        }
        let id = self.store.session_for_provider(thread).ok().flatten()?;
        self.local
            .by_provider
            .insert(thread.to_string(), id.clone());
        Some(id)
    }

    fn codex_title(&self, thread: &str, st: &RolloutState) -> Option<String> {
        self.local
            .codexw
            .names
            .get(thread)
            .and_then(|n| clean_title(n))
            .or_else(|| st.first_prompt.as_deref().and_then(clean_title))
    }

    pub(super) fn codex_retitle(&mut self, thread: &str, name: &str) {
        let Some(sid) = self.codex_session_of(thread) else {
            return;
        };
        let Some(entry) = self.sessions.get(&sid) else {
            return;
        };
        if entry.title_is_custom || entry.session.source != SessionSource::Codex {
            return;
        }
        if let Some(title) = clean_title(name) {
            if entry.session.title.as_deref() != Some(title.as_str()) {
                self.set_title(&sid, Some(title));
            }
        }
    }

    /// Where a thread sits: a chat of Codex's app (no project) and a thread in Shelltown's own discussions folder (a Codex
    /// discussion) are in the Hot desks; any other folder is read for its project.
    fn codex_placement(&mut self, cwd: Option<&str>, now: u64) -> Placement {
        match cwd {
            Some(c) if codexlog::is_chat_dir(c, &self.o.home) || self.in_discussion_folder(c) => {
                self.hotdesks_placement()
            }
            Some(c) => {
                self.detect_bounded(c);
                self.place_for_cwd(Some(c), now)
            }
            None => self.place_for_cwd(None, now),
        }
    }

    pub(super) fn apply_codex_thread(&mut self, seen: Seen, now: u64, fresh: &mut usize) {
        // Every thread read, hosted, observed or hidden, says where the account stands.
        self.quota_codex_rollout(&seen.state);
        let Seen {
            id: thread,
            archived,
            state,
        } = seen;
        let Some(meta) = state.meta.clone().filter(|m| m.id == thread) else {
            return;
        };
        let existing = self.codex_session_of(&thread);
        let exec = is_exec(&meta);
        // Archived in Codex, or a `codex exec` run that is over and that Shelltown's terminal does not continue.
        let archived = archived
            || (exec_run_over(&state, now)
                && !existing
                    .as_ref()
                    .is_some_and(|sid| self.hosted.procs.contains_key(sid)));
        let real_cwd = meta.cwd.as_deref().map(codexlog::canonical_cwd);
        let verdict = visibility::decide_codex(
            real_cwd.as_deref(),
            meta.originator.as_deref(),
            &self.o.data_dir,
            &self.visibility_prefs(),
        );
        if matches!(verdict, Verdict::Hide(_)) || meta.subagent {
            if let Some(sid) = existing {
                self.hide_session(&sid);
            }
            return;
        }
        if existing.is_some() {
            self.local.codexw.awaiting.remove(&thread);
        }
        let Some(sid) = existing else {
            // The first rollout of a Codex Shelltown just launched in that folder: the hosted session binds it within a second.
            // An observed copy made meanwhile would keep the thread from it (no thread, no delivery evidence) and show the
            // conversation twice, "started elsewhere" (issue 123; seen with codex-cli 0.167). Codex writes its rollout at the first
            // message, which may come long after its launch: the wait counts from when the observer first sees the thread.
            let seen_at = *self
                .local
                .codexw
                .awaiting
                .entry(thread.clone())
                .or_insert(now);
            if !archived && self.hosted_codex_awaits(meta.cwd.as_deref(), meta.started_ms, seen_at)
            {
                return;
            }
            self.local.codexw.awaiting.remove(&thread);
            let phase_resting = matches!(state.phase(now), Phase::Resting { .. } | Phase::Silent);
            if !archived && phase_resting && *fresh >= NEW_SHOWN_MAX {
                return;
            }
            self.codex_create_observed(&thread, &meta, &state, archived, now);
            if !archived {
                *fresh += 1;
            }
            return;
        };
        // Back from hidden: the rule shows it again.
        let hidden = self
            .store
            .visibility_rows(Some(&sid))
            .ok()
            .and_then(|rows| rows.into_iter().next())
            .is_some_and(|r| r.hidden);
        if hidden {
            if let Err(e) = self.store.set_hidden(&sid, false) {
                log("store.set_hidden", &e.to_string());
            }
            self.projects_changed();
            self.codex_forget_applied(&thread);
        }
        self.codex_file(&thread, &sid, archived, exec, now);
        if archived || !self.sessions.contains_key(&sid) {
            return;
        }
        self.codex_apply_state(&sid, &thread, &state, now);
    }

    /// Applies a thread's "filed" state when it changed: into the archives, or back from them to its place.
    fn codex_file(&mut self, thread: &str, sid: &str, filed: bool, exec: bool, now: u64) {
        let previous = self.codex_applied(thread, filed, exec);
        if previous == Some(filed) {
            return;
        }
        if filed {
            if self.sessions.contains_key(sid) {
                self.archive_session(sid, now);
            }
        } else if !self.sessions.contains_key(sid) {
            if let Err(e) = self.unarchive(sid) {
                log("codex.unarchive", &format!("{e:?}"));
            }
        }
    }

    /// Records the filed state applied to a thread, and returns the one applied before. For a `codex exec` run that state is
    /// kept in the store too (`exec_filed_key`): the first look after a start reads it back instead of filing the run again.
    fn codex_applied(&mut self, thread: &str, filed: bool, exec: bool) -> Option<bool> {
        let mut previous = self
            .local
            .codexw
            .applied_archived
            .insert(thread.to_string(), filed);
        if !exec {
            return previous;
        }
        let key = exec_filed_key(thread);
        if previous.is_none() {
            previous = match self.store.meta(&key) {
                Ok(v) => v.map(|v| v == "1"),
                Err(e) => {
                    log("store.meta", &e.to_string());
                    None
                }
            };
        }
        if previous != Some(filed) {
            if let Err(e) = self.store.set_meta(&key, if filed { "1" } else { "0" }) {
                log("store.set_meta", &e.to_string());
            }
        }
        previous
    }

    /// The thread's state must be applied again, whatever was applied before (back from hidden, or gone from Codex's folders).
    fn codex_forget_applied(&mut self, thread: &str) {
        self.local.codexw.applied_archived.remove(thread);
        if let Err(e) = self.store.delete_meta(&exec_filed_key(thread)) {
            log("store.delete_meta", &e.to_string());
        }
    }

    /// Title, state, model of a thread on stage.
    pub(super) fn codex_apply_state(
        &mut self,
        sid: &str,
        thread: &str,
        st: &RolloutState,
        now: u64,
    ) {
        let title = self.codex_title(thread, st);
        let waiting = self
            .local
            .codexw
            .waiting
            .get(thread)
            .copied()
            .filter(|_| matches!(st.phase(now), Phase::Working { .. }));
        let sig = format!("{}|{waiting:?}", st.signature(now));
        let changed_sig = self
            .local
            .codexw
            .signatures
            .insert(thread.to_string(), sig.clone())
            .as_deref()
            != Some(sig.as_str());
        if matches!(st.phase(now), Phase::Working { .. }) {
            self.local
                .codexw
                .working
                .insert(thread.to_string(), st.clone());
            self.local.codexw.next_working_check = now + TICK_WORKING_MS;
        } else {
            self.local.codexw.working.remove(thread);
            self.local.codexw.waiting.remove(thread);
        }
        let Some(entry) = self.sessions.get_mut(sid) else {
            return;
        };
        if let Some(m) = &st.model {
            if entry.session.model.as_ref().map(|x| x.id.as_str()) != Some(m.as_str()) {
                entry.session.model = Some(ModelInfo {
                    id: m.clone(),
                    label: Some(m.clone()),
                });
            }
        }
        if let (Some(a), Some(s)) = (&st.approval, &st.sandbox) {
            entry.session.codex_mode = Some(crate::modes::codex_mode_of(a, s));
        }
        if !entry.title_is_custom && title.is_some() && entry.session.title != title {
            entry.session.title = title;
        }
        entry.session.stats.messages = entry.session.stats.messages.max(st.turns);
        if changed_sig {
            entry.facts = observed_facts(st, now);
            if let Some(question) = waiting {
                entry.facts.apply(
                    &Signal::PermissionAsked {
                        source: StateSource::Adapter,
                        question,
                    },
                    now,
                );
            }
        }
        self.refresh_session(sid);
        self.session_changed(sid, false);
    }

    pub(super) fn codex_recheck_working(&mut self, now: u64) {
        let working: Vec<(String, RolloutState)> = self
            .local
            .codexw
            .working
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        for (thread, st) in working {
            if let Some(sid) = self.codex_session_of(&thread) {
                // A `codex exec` run silent for so long that its process is gone (the clock jumped: the Mac slept meanwhile).
                if exec_run_over(&st, now) && !self.hosted.procs.contains_key(&sid) {
                    self.local.codexw.working.remove(&thread);
                    self.local.codexw.waiting.remove(&thread);
                    self.codex_file(&thread, &sid, true, true, now);
                    continue;
                }
                self.codex_apply_state(&sid, &thread, &st, now);
            } else {
                self.local.codexw.working.remove(&thread);
            }
        }
    }

    fn codex_create_observed(
        &mut self,
        thread: &str,
        meta: &codexlog::Meta,
        st: &RolloutState,
        archived: bool,
        now: u64,
    ) {
        let sid = format!("ses_{}", random_hex(12));
        let started = meta.started_ms.unwrap_or(now);
        let title = self.codex_title(thread, st);
        let mut session = self.base_session(
            &sid,
            thread,
            shelltown_core::sessionfile::EntryKind::Unknown,
            meta.cli_version.as_deref(),
            None,
            started,
            now,
        );
        session.source = SessionSource::Codex;
        session.provider.kind = ProviderRefKind::Codex;
        session.provider.session_id = Some(thread.to_string());
        session.provider.entry = entry_of(meta);
        session.title = title;
        session.experimental = false;
        session.capabilities = codex_observed_capabilities(false);
        session.terminal.available = false;
        session.terminal.level = TerminalLevel::None;
        session.stats.messages = st.turns;
        session.process_alive = None;
        if let Some(m) = &st.model {
            session.model = Some(ModelInfo {
                id: m.clone(),
                label: None,
            });
        }
        if let (Some(a), Some(s)) = (&st.approval, &st.sandbox) {
            session.codex_mode = Some(crate::modes::codex_mode_of(a, s));
        }
        let cwd = meta
            .cwd
            .as_deref()
            .filter(|c| c.starts_with('/'))
            .map(codexlog::canonical_cwd);
        let (project, room, branch, worktree, workdir) = self.codex_placement(cwd.as_deref(), now);
        session.room_id = room;
        session.project_id = project;
        session.branch = branch;
        session.worktree = worktree;
        session.workdir = workdir;
        self.local
            .by_provider
            .insert(thread.to_string(), sid.clone());
        self.codex_applied(thread, archived, is_exec(meta));
        if archived {
            session.archived = true;
            session.archived_at = Some(started);
            session.state_reason = Some(shelltown_core::label::Label::new("state.history_only"));
            session.state_source = StateSource::Transcript;
            if let Err(e) = self.store.save_session(&session, Some(thread), false) {
                log("store.save_session", &e.to_string());
            }
            return;
        }
        session.seat = self.free_seat(&session.room_id);
        if let Err(e) = self.store.save_session(&session, Some(thread), false) {
            log("store.save_session", &e.to_string());
        }
        let facts = observed_facts(st, now);
        self.local
            .codexw
            .signatures
            .insert(thread.to_string(), st.signature(now));
        if matches!(st.phase(now), Phase::Working { .. }) {
            self.local
                .codexw
                .working
                .insert(thread.to_string(), st.clone());
        }
        self.enter_scene(
            SessionEntry {
                last_sent: Map::new(),
                session,
                provider_id: Some(thread.to_string()),
                title_is_custom: false,
                facts,
                demo: false,
                dirty: true,
                cwd,
                todos: Vec::new(),
                listed_in_agents: false,
                stopped_at: None,
                lost_at: None,
                driver_alive: false,
                ended_with_app: false,
            },
            &[],
            now,
        );
    }

    /// Known threads whose file has disappeared from both folders: deleted in Codex, hence hidden (nothing is erased).
    pub(super) fn codex_hide_vanished(&mut self, listed: &HashMap<String, bool>) {
        let Ok(rows) = self.store.visibility_rows(None) else {
            return;
        };
        for row in rows {
            if row.source != SessionSource::Codex.as_str()
                || row.hidden
                || !codexlog::is_thread_id(&row.provider_id)
                || listed.contains_key(&row.provider_id)
            {
                continue;
            }
            self.hide_session(&row.id);
            self.codex_forget_applied(&row.provider_id);
            self.local.codexw.signatures.remove(&row.provider_id);
            self.local.codexw.working.remove(&row.provider_id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::local::codexwatch::fixtures::{done, line, meta, started, ID_A};

    #[test]
    fn observed_facts_follow_the_phase() {
        let mut st = RolloutState::default();
        for l in [meta(ID_A, "/a", "x"), started()] {
            st.feed(l.trim_end().as_bytes());
        }
        let now = st.last_event_ms.unwrap() + 1_000;
        let f = observed_facts(&st, now);
        assert!(f.current_tool().is_none());
        st.feed(done().trim_end().as_bytes());
        let g = observed_facts(&st, now + 60_000);
        assert!(g.current_tool().is_none());
    }

    #[test]
    fn a_codex_exec_run_is_over_once_its_turn_ends_and_an_interactive_thread_never_is() {
        let fed = |lines: &[String]| {
            let mut st = RolloutState::default();
            for l in lines {
                st.feed(l.trim_end().as_bytes());
            }
            st
        };
        // `meta` writes an `exec` thread.
        let starting = fed(&[meta(ID_A, "/a", "codex_exec")]);
        let t = starting.last_event_ms.unwrap();
        assert!(!exec_run_over(&starting, t + 1_000), "a run starting");
        assert!(
            exec_run_over(&starting, t + codexlog::STALE_TURN_MS + 1),
            "a run that never began its turn"
        );
        let working = fed(&[meta(ID_A, "/a", "codex_exec"), started()]);
        assert!(!exec_run_over(&working, t + 2_000));
        // Quiet for longer than the display allows (`Phase::Silent`): still a live run, a long build writes nothing.
        let quiet = t + codexlog::STALE_TOOL_MS + 2_000;
        assert_eq!(working.phase(quiet), Phase::Silent);
        assert!(!exec_run_over(&working, quiet), "quiet is not over");
        assert!(
            exec_run_over(&working, t + EXEC_GONE_MS + 2_000),
            "silent for hours: the run was killed"
        );
        let done_run = fed(&[meta(ID_A, "/a", "codex_exec"), started(), done()]);
        assert!(exec_run_over(&done_run, t + 10_000));
        // Ctrl-C: Codex writes the turn's end, the run is over at once.
        let interrupted = fed(&[
            meta(ID_A, "/a", "codex_exec"),
            started(),
            line(
                "2026-11-08T12:00:05.000Z",
                "event_msg",
                "{\"type\":\"turn_aborted\",\"reason\":\"interrupted\"}",
            ),
        ]);
        assert!(exec_run_over(&interrupted, t + 6_000));
        // The same thread from Codex's app or `codex`: Codex lists it, so it is never over by itself.
        let interactive = fed(&[
            meta(ID_A, "/a", "codex-tui").replace("\"exec\"", "\"cli\""),
            started(),
            done(),
        ]);
        assert_eq!(
            interactive.meta.as_ref().unwrap().source.as_deref(),
            Some("cli")
        );
        assert!(!exec_run_over(&interactive, t + 10_000));
        assert!(!exec_run_over(&RolloutState::default(), t), "nothing read");
    }

    #[test]
    fn titles_are_neutralised_and_never_an_identifier() {
        assert_eq!(
            clean_title("  Créer une discussion de test \n").as_deref(),
            Some("Créer une discussion de test")
        );
        assert_eq!(clean_title(ID_A), None);
        assert!(clean_title("sk-ant-api03-AAAAAAAAAAAAAAAAAAAAAAAA ok")
            .is_none_or(|t| !t.contains("AAAAAAAA")));
    }
}
