//! `claude agents --json --all`: the reference list of the conversations Claude Code knows, read rarely on a dedicated
//! thread (its absence is tolerated). The session file of a live process stays the authority; the list adds the others.
use super::entry_kind;
use crate::engine::{Engine, Internal};
use crate::spawn::run_capture;
use crate::util::{now_ms, process_exists};
use shelltown_core::derive::Signal;
use shelltown_core::protocol::*;
use shelltown_core::sessionfile::{parse_agent_list, AgentEntry};
use std::collections::HashSet;
use std::time::Duration;

/// A list asked for again soon (a process ended) still waits this long after the previous one.
const AGENT_MIN_INTERVAL_MS: u64 = 30_000;
/// A list of `claude agents` read less than this long ago is current enough for a takeover.
const AGENT_FRESH_MS: u64 = 3_000;
/// A list that waits for the signature check of `claude` is asked again this soon.
const AGENT_SIGNATURE_WAIT_MS: u64 = 1_000;

impl Engine {
    /// A process ended: the list is read again soon, for what Claude Code now says of its conversation.
    pub(super) fn request_agents_soon(&mut self) {
        if !self.o.agents_cli {
            return;
        }
        let at = (self.local.last_agents_at + AGENT_MIN_INTERVAL_MS).max(now_ms() + 500);
        if self.local.next_agents_at > at {
            self.local.next_agents_at = at;
        }
    }

    /// Runs `claude agents --json --all` on a thread of its own, once the binary's signature is verified; the answer comes back
    /// as `Internal::AgentList` (`on_agent_list`).
    pub(super) fn start_agent_list(&mut self, now: u64) {
        self.local.next_agents_at = now + self.o.agents_every_ms;
        self.local.last_agents_at = now;
        let Some(path) = self.resolve_claude() else {
            let _ = self.internal_tx.send(Internal::AgentList {
                stdout: None,
                ok: false,
            });
            return;
        };
        // The binary must carry the publisher's signature: we do not launch just any `claude` found. It is checked once per file
        // identity, off the engine loop (`claude_usable`, the run on a guard thread ahead of the background reads): the list waits
        // for it, and a refused `claude` gets no list.
        if !self.claude_cached(&path) {
            if self.claude_problem(&path).is_none() {
                self.claude_signature_check(false);
                self.local.next_agents_at = now + AGENT_SIGNATURE_WAIT_MS;
            }
            return;
        }
        // Run off this thread: still the very file that was verified, read again right before it runs.
        let expected = self.claude_identity(&path);
        self.local.agents_running = true;
        self.stats.agent_list_calls += 1;
        let tx = self.internal_tx.clone();
        let timeout = Duration::from_millis(self.o.agents_timeout_ms);
        let home = self.o.home.clone();
        let config_dir = if self.o.set_config_dir {
            Some(self.o.claude_home.to_string_lossy().into_owned())
        } else {
            None
        };
        let spawned = std::thread::Builder::new()
            .name("shelltown-agents".into())
            .stack_size(256 * 1024)
            .spawn(move || {
                let mut env: Vec<(&str, &str)> = vec![
                    ("HOME", home.as_str()),
                    ("PATH", "/usr/bin:/bin:/usr/sbin:/sbin"),
                    ("LANG", "en_US.UTF-8"),
                    ("DISABLE_AUTOUPDATER", "1"),
                    ("DISABLE_TELEMETRY", "1"),
                    ("DISABLE_ERROR_REPORTING", "1"),
                    ("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC", "1"),
                ];
                if let Some(dir) = &config_dir {
                    env.push(("CLAUDE_CONFIG_DIR", dir.as_str()));
                }
                let user = crate::util::user_env();
                env.extend(user.iter().map(|(k, v)| (k.as_str(), v.as_str())));
                // A file rewritten in place since its check is not run: the list is "unreadable".
                let ran = super::still_verified(&path, expected.as_ref())
                    .then(|| {
                        run_capture(
                            &path,
                            &["agents", "--json", "--all"],
                            &env,
                            timeout,
                            8 * 1024 * 1024,
                        )
                    })
                    .and_then(Result::ok);
                let message = match ran {
                    Some(out) if out.status == Some(0) && !out.timed_out => Internal::AgentList {
                        stdout: Some(out.stdout),
                        ok: true,
                    },
                    _ => Internal::AgentList {
                        stdout: None,
                        ok: false,
                    },
                };
                let _ = tx.send(message);
            });
        if spawned.is_err() {
            self.local.agents_running = false;
        }
    }

    /// Does a list read less than `AGENT_FRESH_MS` ago show a live process for this session? Only a positive answer is
    /// trusted: a session that is not listed may have been opened since, so the caller asks `claude agents` itself.
    pub(crate) fn agent_listed_alive(&self, uuid: &str) -> bool {
        let l = &self.local;
        l.agents_listed_at != 0
            && now_ms().saturating_sub(l.agents_listed_at) <= AGENT_FRESH_MS
            && l.agents_listed
                .iter()
                .any(|(id, pid)| id == uuid && pid.is_some_and(process_exists))
    }

    /// The one notion of "has a process elsewhere" for an observed session: the process table or the facts' own answer. The
    /// capabilities (`processAlive`) and the engine's decisions use it alike.
    pub(crate) fn observed_alive(&self, sid: &str, session: &Session) -> bool {
        self.local.proc_alive(sid) || session.process_alive == Some(true)
    }

    /// The two-writers check of a resume, before `claude agents` is asked (`agent_alive`): the process table and the session files,
    /// which are the authority. The facts' own answer counts only when the list is never asked: a process they took from an
    /// older list is not proof, the resume asks again, and an unreadable answer refuses rather than guesses.
    pub(crate) fn alive_for_resume(&self, sid: &str, session: &Session) -> bool {
        self.local.proc_alive(sid) || (!self.o.agents_cli && session.process_alive == Some(true))
    }

    /// The list's answer: each conversation in it applied, and one gone from it with no process any more ended.
    pub fn on_agent_list(&mut self, stdout: Option<Vec<u8>>, ok: bool) {
        self.local.agents_running = false;
        if !ok {
            // It may have been updated, hence moved: the next call looks again (`resolve_claude` keeps no path).
            return;
        }
        self.local.agents_ok_once = true;
        let Some(bytes) = stdout else { return };
        let entries = parse_agent_list(&bytes);
        let now = now_ms();
        self.local.agents_listed = entries
            .iter()
            .map(|a| (a.session_id.clone(), a.pid))
            .collect();
        // How old the list is: from when it was asked for, not from when its answer came (a slow answer is no fresher).
        self.local.agents_listed_at = self.local.last_agents_at;
        let mut seen = HashSet::new();
        for entry in &entries {
            seen.insert(entry.session_id.clone());
            self.apply_agent_entry(entry, now);
        }
        // Removed from the list (`claude rm`) and without a process: the source erased it.
        let vanished: Vec<String> = self.local.agents_seen.difference(&seen).cloned().collect();
        for uuid in vanished {
            if let Some(id) = self.local.by_provider.get(&uuid).cloned() {
                if !self.local.proc_alive(&id) {
                    if let Some(entry) = self.sessions.get_mut(&id) {
                        if entry.listed_in_agents {
                            entry.facts.apply(
                                &Signal::SessionEnded {
                                    source: StateSource::AgentList,
                                },
                                now,
                            );
                        }
                    }
                    self.refresh_session(&id);
                }
            }
        }
        self.local.agents_seen = seen;
    }

    /// A conversation the list names, bound to its session; unless a live process's file speaks for it, or it sits in the
    /// archives with no process.
    fn apply_agent_entry(&mut self, a: &AgentEntry, now: u64) {
        if self.live_hidden(&a.session_id, a.entrypoint.as_deref(), a.cwd.as_deref()) {
            return;
        }
        // A live process has its session file: it is the authority.
        if let Some(pid) = a.pid {
            if self
                .local
                .procs
                .get(&pid)
                .is_some_and(|p| p.uuid == a.session_id)
            {
                return;
            }
        }
        let known = self
            .local
            .by_provider
            .get(&a.session_id)
            .cloned()
            .or_else(|| {
                self.store
                    .session_for_provider(&a.session_id)
                    .ok()
                    .flatten()
            });
        let archived_elsewhere = known
            .as_ref()
            .is_some_and(|id| !self.sessions.contains_key(id));
        let has_process = a.pid.is_some_and(process_exists);
        if archived_elsewhere && !has_process {
            // In the archives and without a process: it stays there.
            return;
        }
        let first = [Signal::AgentList {
            has_process,
            status: a.status,
            waiting_for: a.waiting_for.clone(),
            source_state: a.source_state.clone(),
        }];
        let id = self.bind_session(
            &a.session_id,
            a.cwd.as_deref(),
            a.entry,
            None,
            a.name.as_deref(),
            a.started_at,
            now,
            &first,
        );
        let proposed_title = self.title_for(&a.session_id, a.name.as_deref());
        if let Some(entry) = self.sessions.get_mut(&id) {
            entry.listed_in_agents = true;
            entry.session.provider.entry = entry_kind(a.entry);
            if entry.cwd.is_none() {
                entry.cwd.clone_from(&a.cwd);
            }
            if let Some(title) = proposed_title {
                if !entry.title_is_custom && !self.o.count_only {
                    entry.session.title = Some(title);
                }
            }
            entry.facts.apply(&first[0], now);
        }
        self.ensure_tail(&id, &a.session_id, a.cwd.as_deref(), None);
        self.refresh_session(&id);
    }
}
