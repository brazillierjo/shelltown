//! What a handover reads and what comes back (issue #42, decision 0028), around `handover.rs`.
//!
//! * `material`: what Shelltown holds of a conversation, from its own messages or, for a Codex thread it holds none of (observed, or run in
//!   a terminal of the engine), from the **tail of the thread's own log**: a bounded read that refuses links, neutralised and fenced
//!   downstream. When nothing can be read the note says so.
//! * `codex.models`: what `codex debug models` lists on this machine, never invented.
//! * `handover.feedback`, `handover.handBack`, `handover.feedbackMark`: the points a reviewing conversation left, which of them are
//!   still open, and the one-click return of the chosen ones to the conversation the work came from.
//! * Notices: one line in each conversation that says what was handed over, to whom.
use crate::conn::ConnId;
use crate::engine::Engine;
use crate::handover::{agent_of, text_of};
use crate::requests::{bad_request, from_store, Res};
use crate::runs::Outcome;
use crate::spawn::run_capture;
use crate::util::{log, now_ms};
use shelltown_core::feedback::{
    back_message, comment_from_request, findings_from_reply, Finding, Origin,
};
use shelltown_core::label::Label;
use shelltown_core::neutralize::{mask_secrets, neutralize_line};
use shelltown_core::protocol::*;
use shelltown_core::rollout::{digest, Digest, Touch};
use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::time::{Duration, Instant};

/// Messages read to find the requests and replies of a conversation.
const RECENT: u64 = 120;
/// The tail of a rollout that is read (bytes).
const ROLLOUT_TAIL: u64 = 2 * 1024 * 1024;
/// How long the catalog of Codex's models is kept.
const MODELS_TTL: Duration = Duration::from_secs(300);
/// Longest `codex debug models` waits (a cold `codex` takes more than a second; under the page's 10 s for `codex.models`), and the
/// most it may print.
const MODELS_WAIT: Duration = Duration::from_secs(8);
/// A read that failed or listed nothing is kept this long: enough to stop a storm of `codex` runs, short enough that the next
/// New session dialog reads again.
const MODELS_FAILED_TTL: Duration = Duration::from_secs(3);
const MODELS_MAX_BYTES: usize = 4 * 1024 * 1024;
/// Models listed.
const MODELS_MAX: usize = 40;

/// Where what the note says was read from.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Content {
    Conversation,
    Rollout,
    TitleOnly,
}

/// What Shelltown holds of a conversation.
pub(crate) struct Material {
    pub files: Vec<ChangedFile>,
    pub files_omitted: u64,
    pub checks: Vec<CheckRun>,
    pub checks_omitted: u64,
    pub partial: bool,
    /// What the person wrote, oldest first.
    pub requests: Vec<String>,
    /// What the agent answered, oldest first.
    pub replies: Vec<String>,
    pub content: Content,
}

/// The state of the catalog of Codex's models.
#[derive(Default)]
pub struct ModelsCache {
    at: Option<Instant>,
    list: Vec<CodexModel>,
    /// When a read last failed or listed nothing.
    failed_at: Option<Instant>,
}

fn path_ref(path: &str, cwd: Option<&str>) -> PathRef {
    // Whole path components only: `/work/shop2/a.ts` is not inside `/work/shop`.
    let rel = cwd
        .filter(|c| !c.is_empty())
        .and_then(|c| Path::new(path).strip_prefix(c).ok())
        .and_then(|r| r.to_str());
    match rel {
        Some(r) if !r.is_empty() => project_path(r),
        _ if path.starts_with('/') || path.starts_with('~') => {
            let parts: Vec<&str> = path.split('/').filter(|p| !p.is_empty()).collect();
            let tail = parts[parts.len().saturating_sub(2)..].join("/");
            PathRef {
                display: format!("…/{}", neutralize_line(&tail, 200)),
                scope: PathRefScope::External,
                ref_: None,
            }
        }
        _ => project_path(path),
    }
}

fn project_path(p: &str) -> PathRef {
    PathRef {
        display: neutralize_line(p, 240),
        scope: PathRefScope::Project,
        ref_: None,
    }
}

fn changed_file(path: &str, touch: Touch, cwd: Option<&str>) -> ChangedFile {
    ChangedFile {
        path: path_ref(path, cwd),
        change: match touch {
            Touch::Created => ChangedFileChange::Create,
            Touch::Modified => ChangedFileChange::Modify,
            Touch::Deleted => ChangedFileChange::Delete,
        },
        added: 0,
        removed: 0,
        edits: 1,
        last_at: 0,
        language: None,
        hunks: Vec::new(),
        truncated: false,
    }
}

/// Commands that look like a check (tests, types, lint, build, format) with how they ended.
fn checks_of(d: &Digest) -> Vec<CheckRun> {
    d.commands
        .iter()
        .filter_map(|(command, exit)| {
            let kind = shelltown_core::review::check_kind(command)?;
            Some(CheckRun {
                message_id: "rollout".to_string(),
                command: neutralize_line(&mask_secrets(command).text, 300),
                kind,
                outcome: match exit {
                    Some(0) => CheckRunOutcome::Passed,
                    Some(_) => CheckRunOutcome::Failed,
                    None => CheckRunOutcome::NoResult,
                },
                exit_code: *exit,
                at: None,
                duration_ms: None,
                summary: None,
                tail: None,
            })
        })
        .collect()
}

/// The tail of a regular file with one name, and whether it is the whole file.
fn read_tail(path: &Path) -> Option<(Vec<u8>, bool)> {
    let mut f = shelltown_core::safeio::open_regular_single(path).ok()?;
    let len = f.metadata().ok()?.len();
    let start = len.saturating_sub(ROLLOUT_TAIL);
    f.seek(SeekFrom::Start(start)).ok()?;
    let mut buf = Vec::new();
    f.take(ROLLOUT_TAIL).read_to_end(&mut buf).ok()?;
    Some((buf, start == 0))
}

impl Engine {
    /// The most recent messages of a conversation, split into what the person wrote (only: never another session's message or a task
    /// notification) and what the agent answered, oldest first.
    fn texts_of(&self, id: &str) -> Res<(Vec<String>, Vec<String>)> {
        let (mut requests, mut replies) = (Vec::new(), Vec::new());
        for m in self.recent_messages(id, RECENT)? {
            if m.subagent_id.is_some() {
                continue;
            }
            let text = text_of(&m);
            if text.trim().is_empty() {
                continue;
            }
            match m.role {
                MessageRole::Human
                    if matches!(m.origin, MessageOrigin::Shelltown | MessageOrigin::Terminal) =>
                {
                    requests.push(text);
                }
                MessageRole::Assistant => replies.push(text),
                _ => {}
            }
        }
        Ok((requests, replies))
    }

    /// Shelltown holds no reply of the agent in this conversation: a Codex thread it only observes, or runs in a terminal (the only
    /// messages it may hold are the ones the person sent from here).
    fn holds_no_reply(&self, id: &str) -> bool {
        self.recent_messages(id, RECENT)
            .is_ok_and(|m| !m.iter().any(|x| x.role == MessageRole::Assistant))
    }

    /// The last final answer of a Codex conversation, from its thread's own log: Shelltown's store holds none of a Codex
    /// thread's replies. What a meeting relays from a Codex participant (issue 116).
    pub(crate) fn codex_last_reply(&self, sid: &str) -> Option<String> {
        let s = &self.sessions.get(sid)?.session;
        if agent_of(s) != Some("codex") || self.is_demo(sid) {
            return None;
        }
        let thread = s
            .provider
            .session_id
            .clone()
            .filter(|t| crate::sessions::is_thread_id(t))?;
        let root = Path::new(&self.o.home).join(".codex").join("sessions");
        let path = crate::hosted::find_rollout_of(&root, &thread)?;
        let (bytes, whole) = read_tail(&path)?;
        digest(&bytes, whole).replies.pop()
    }

    /// What the tail of a Codex thread's own log says. Nothing found is `TitleOnly`.
    fn rollout_material(&self, s: &Session) -> Material {
        let thread = s
            .provider
            .session_id
            .clone()
            .filter(|t| crate::sessions::is_thread_id(t));
        let cwd = self.sessions.get(&s.id).and_then(|e| e.cwd.clone());
        let read = thread.and_then(|t| {
            let root = Path::new(&self.o.home).join(".codex").join("sessions");
            let path = crate::hosted::find_rollout_of(&root, &t)?;
            read_tail(&path)
        });
        let d = read.map(|(bytes, whole)| digest(&bytes, whole));
        let empty = d.as_ref().is_none_or(|d| {
            d.requests.is_empty()
                && d.replies.is_empty()
                && d.files.is_empty()
                && d.commands.is_empty()
        });
        let d = d.unwrap_or_default();
        Material {
            files: d
                .files
                .iter()
                .map(|(p, t)| changed_file(p, *t, cwd.as_deref()))
                .collect(),
            files_omitted: 0,
            checks: checks_of(&d),
            checks_omitted: 0,
            partial: d.partial,
            requests: d.requests.clone(),
            replies: d.replies.clone(),
            content: if empty {
                Content::TitleOnly
            } else {
                Content::Rollout
            },
        }
    }

    /// What Shelltown holds of a conversation: its messages, or for a Codex thread without any reply of the agent, its own log. When
    /// neither has anything, `TitleOnly`.
    /// `lean`: only the requests and replies are wanted (feedback), so the scan of tool calls for files and checks is skipped.
    pub(crate) fn material(&mut self, s: &Session, lean: bool) -> Res<Material> {
        if agent_of(s) == Some("codex") && !self.is_demo(&s.id) && self.holds_no_reply(&s.id) {
            let m = self.rollout_material(s);
            if m.content == Content::Rollout {
                return Ok(m);
            }
        }
        let scan = if lean {
            crate::requests::ReviewScan {
                review: shelltown_core::review::Review {
                    files: Vec::new(),
                    checks: Vec::new(),
                    files_omitted: 0,
                    checks_omitted: 0,
                },
                links: Vec::new(),
                partial: false,
                head_rev: 0,
            }
        } else {
            self.review_of(&s.id)?
        };
        let (requests, replies) = self.texts_of(&s.id)?;
        let nothing = requests.is_empty()
            && replies.is_empty()
            && scan.review.files.is_empty()
            && scan.review.checks.is_empty();
        Ok(Material {
            files: scan.review.files,
            files_omitted: scan.review.files_omitted,
            checks: scan.review.checks,
            checks_omitted: scan.review.checks_omitted,
            partial: scan.partial,
            requests,
            replies,
            content: if nothing && !self.is_demo(&s.id) {
                Content::TitleOnly
            } else {
                Content::Conversation
            },
        })
    }

    // --- Codex models ---------------------------------------------------------------------------------------------

    /// The models `codex debug models` lists (the hidden ones left out), kept for a few minutes. A request that finds no fresh list
    /// waits for a read (`runs.rs`, off the engine loop, at most `MODELS_WAIT`; a request that comes meanwhile joins it), never
    /// the interface, and `codex` runs only when the person uses Codex. A read that failed or listed nothing is kept a few
    /// seconds only (`MODELS_FAILED_TTL`): the next dialog reads again. Empty when Codex is missing or did not answer: nothing
    /// is invented.
    pub(crate) fn codex_models(&mut self) -> Res<Vec<CodexModel>> {
        if let Some(list) = self.codex_models_fresh() {
            return Ok(list);
        }
        if self
            .handover
            .models
            .failed_at
            .is_some_and(|at| at.elapsed() < MODELS_FAILED_TTL)
        {
            return Ok(Vec::new());
        }
        let Some(read) = self.codex_models_read() else {
            return Ok(Vec::new());
        };
        match self.run_for("models", None, read)? {
            Outcome::Models(Some(list)) => Ok(list),
            _ => Ok(Vec::new()),
        }
    }

    fn codex_models_fresh(&self) -> Option<Vec<CodexModel>> {
        let at = self.handover.models.at?;
        (at.elapsed() < MODELS_TTL).then(|| self.handover.models.list.clone())
    }

    /// The read of the models, for a guard thread, when Codex is there.
    fn codex_models_read(&mut self) -> Option<impl FnOnce() -> Outcome + Send + 'static> {
        let bin = self.codex_ready().ok()?;
        let env = self.codex_child_env();
        Some(move || Outcome::Models(read_models(&bin, &env)))
    }

    /// What a read found: models are kept for `MODELS_TTL`; a failed or empty read for `MODELS_FAILED_TTL`.
    pub(crate) fn codex_models_known(&mut self, list: Option<Vec<CodexModel>>) {
        match list {
            Some(list) => {
                self.handover.models = ModelsCache {
                    at: Some(Instant::now()),
                    list,
                    failed_at: None,
                };
            }
            None => self.handover.models.failed_at = Some(Instant::now()),
        }
    }

    pub(crate) fn h_codex_models(
        &mut self,
        _conn: ConnId,
        _p: CodexModelsParams,
    ) -> Res<CodexModelsResult> {
        let models = if self.demo.is_some() {
            demo_models()
        } else {
            self.codex_models()?
        };
        // The demo reads nothing of the person's: its first model, no configured effort.
        let configured = if self.demo.is_some() {
            (None, None)
        } else {
            self.codex_configured()
        };
        let (default_model, default_effort) = codex_defaults(&models, configured);
        Ok(CodexModelsResult {
            available: !models.is_empty(),
            models,
            default_model,
            default_effort,
        })
    }

    /// `claude.defaults`: what the person's `~/.claude/settings.json` says Claude Code runs when Shelltown passes no model or effort
    /// (issue 113). Bounded read, each value checked; none of it in the demo.
    pub(crate) fn h_claude_defaults(
        &mut self,
        _conn: ConnId,
        _p: ClaudeDefaultsParams,
    ) -> Res<ClaudeDefaultsResult> {
        let read = (self.demo.is_none())
            .then(|| Path::new(&self.o.home).join(".claude/settings.json"))
            .and_then(|path| shelltown_core::safeio::read_regular(&path, 256 * 1024).ok());
        Ok(claude_defaults(read.as_deref()))
    }

    /// What the person's `~/.codex/config.toml` says Codex runs when none is passed (`model`, `model_reasoning_effort`). A small
    /// file, read bounded each time the list is asked for.
    fn codex_configured(&self) -> (Option<String>, Option<String>) {
        let path = Path::new(&self.o.home).join(".codex/config.toml");
        match shelltown_core::safeio::read_regular(&path, 256 * 1024) {
            Ok(bytes) => {
                let c = shelltown_core::capabilities::parse_codex_config(&String::from_utf8_lossy(
                    &bytes,
                ));
                (c.model, c.effort)
            }
            Err(_) => (None, None),
        }
    }

    /// A model and effort asked for a Codex session must be ones Codex lists: nothing else reaches its command line.
    pub(crate) fn codex_choice_checked(
        &mut self,
        model: Option<&str>,
        effort: Option<&str>,
    ) -> Res<()> {
        if model.is_none() && effort.is_none() {
            return Ok(());
        }
        let models = self.codex_models()?;
        let chosen = match model {
            Some(m) => models.iter().find(|x| x.id == m),
            // An effort belongs to a model: without one there is nothing to check it against.
            None => None,
        }
        .ok_or_else(bad_request)?;
        match effort {
            Some(e) if !chosen.efforts.iter().any(|x| x == e) => Err(bad_request()),
            _ => Ok(()),
        }
    }

    /// A worktree of the project for a new Codex session: a git repository whose configuration is approved (a worktree copies it), made
    /// with the hardened git call Claude sessions use (nothing global, no hook, nothing written outside the project and Shelltown's own
    /// folder).
    pub(crate) fn worktree_for(
        &mut self,
        project_id: &str,
        root: &Path,
    ) -> Res<std::path::PathBuf> {
        let git = self
            .projects
            .get(project_id)
            .is_some_and(|x| x.project.kind == ProjectKind::Git);
        if !git {
            return Err(crate::handover::denied("handover.worktree_not_git"));
        }
        if !self.trust_approved(Some(project_id)) {
            return Err(crate::handover::denied("gesture.repo_trust"));
        }
        self.make_worktree(root, project_id)
    }

    // --- Feedback ---------------------------------------------------------------------------------------------------

    /// The conversation a reviewer was handed over from: the other side of its incoming link, the most recent.
    fn feedback_target(&self, reviewer: &Session) -> Option<HandoverFeedbackResultTarget> {
        let rows = if self.is_demo(&reviewer.id) {
            self.handover.demo.clone()
        } else {
            self.store.handovers_of(&reviewer.id).ok()?
        };
        let me = agent_of(reviewer)?;
        let row = rows
            .into_iter()
            .filter(|r| r.to_id == reviewer.id && r.from_agent != me)
            .max_by_key(|r| r.at)?;
        let other = self.known_session_pub(&row.from_id).ok()?;
        // It runs and takes a message, or a send resumes it (a stopped terminal session, a takeover).
        let can_take =
            other.capabilities.can_reply.allowed || other.capabilities.can_resume.allowed;
        Some(HandoverFeedbackResultTarget {
            session_id: row.from_id,
            agent: if row.from_agent == "codex" {
                HandoverFeedbackResultTargetAgent::Codex
            } else {
                HandoverFeedbackResultTargetAgent::Claude
            },
            title: other.title.as_deref().map(|t| neutralize_line(t, 200)),
            can_take_message: can_take,
        })
    }

    /// The points of a reviewer, with their states.
    fn feedback_items(&mut self, s: &Session) -> Res<(Vec<HandbackItem>, Content, bool)> {
        let m = self.material(s, true)?;
        let mut found: Vec<Finding> = m
            .replies
            .last()
            .map(|r| findings_from_reply(r))
            .unwrap_or_default();
        for text in &m.requests {
            if let Some(c) = comment_from_request(text) {
                if !found.iter().any(|f| f.id == c.id) {
                    found.push(c);
                }
            }
        }
        found.truncate(60);
        let states: HashMap<String, String> = if self.is_demo(&s.id) {
            self.handover.demo_feedback.clone()
        } else {
            self.store
                .feedback_states(&s.id)
                .map_err(from_store)?
                .into_iter()
                .collect()
        };
        let items = found
            .into_iter()
            .map(|f| HandbackItem {
                state: match states.get(&f.id).map(String::as_str) {
                    Some("sent") => HandbackItemState::Sent,
                    Some("resolved") => HandbackItemState::Resolved,
                    _ => HandbackItemState::Open,
                },
                id: f.id,
                text: f.text,
                origin: if f.origin == Origin::Comment {
                    HandbackItemOrigin::Comment
                } else {
                    HandbackItemOrigin::Reply
                },
                file: f.file,
                lines: f.lines.map(|(a, b)| vec![a, b]),
            })
            .collect();
        Ok((items, m.content, m.partial))
    }

    fn message_for(reviewer: &str, items: &[HandbackItem], ids: Option<&[String]>) -> String {
        let chosen: Vec<Finding> = items
            .iter()
            .filter(|i| match ids {
                Some(ids) => ids.contains(&i.id),
                None => i.state == HandbackItemState::Open,
            })
            .map(|i| Finding {
                id: i.id.clone(),
                text: i.text.clone(),
                origin: if i.origin == HandbackItemOrigin::Comment {
                    Origin::Comment
                } else {
                    Origin::Reply
                },
                file: i.file.clone(),
                lines: i
                    .lines
                    .as_ref()
                    .and_then(|l| Some((*l.first()?, *l.get(1)?))),
            })
            .collect();
        let refs: Vec<&Finding> = chosen.iter().collect();
        let say = |code: &str, params: &[(&str, &str)]| crate::decisions::helper_text(code, params);
        back_message(reviewer, &refs, &say)
    }

    pub(crate) fn h_handover_feedback(
        &mut self,
        _conn: ConnId,
        p: HandoverFeedbackParams,
    ) -> Res<HandoverFeedbackResult> {
        let reviewer = self.known_session_pub(&p.session_id)?;
        let Some(agent) = agent_of(&reviewer) else {
            return Err(crate::handover::denied("handover.not_conversation"));
        };
        let (items, content, partial) = self.feedback_items(&reviewer)?;
        let message = Self::message_for(agent, &items, p.item_ids.as_deref());
        Ok(HandoverFeedbackResult {
            reviewer_agent: if agent == "codex" {
                HandoverFeedbackResultReviewerAgent::Codex
            } else {
                HandoverFeedbackResultReviewerAgent::Claude
            },
            target: self.feedback_target(&reviewer),
            items,
            message,
            content: content.into(),
            partial,
        })
    }

    pub(crate) fn h_handover_feedback_mark(
        &mut self,
        _conn: ConnId,
        p: HandoverFeedbackMarkParams,
    ) -> Res<HandoverFeedbackMarkResult> {
        self.known_session_pub(&p.session_id)?;
        let state = match p.state {
            HandoverFeedbackMarkParamsState::Resolved => Some("resolved"),
            HandoverFeedbackMarkParamsState::Open => None,
        };
        self.set_feedback(&p.session_id, &p.item_ids, state);
        Ok(HandoverFeedbackMarkResult {})
    }

    fn set_feedback(&mut self, session_id: &str, ids: &[String], state: Option<&str>) {
        if self.is_demo(session_id) {
            for id in ids {
                match state {
                    Some(s) => self
                        .handover
                        .demo_feedback
                        .insert(id.clone(), s.to_string()),
                    None => self.handover.demo_feedback.remove(id),
                };
            }
        } else if let Err(e) = self
            .store
            .set_feedback_state(session_id, ids, state, now_ms())
        {
            log("store.set_feedback_state", &e.to_string());
        }
    }

    /// Sends the reviewed message to the conversation the reviewer came from, as the person's own message.
    pub(crate) fn h_handover_hand_back(
        &mut self,
        conn: ConnId,
        p: HandoverHandBackParams,
    ) -> Res<HandoverHandBackResult> {
        if p.text.trim().is_empty() {
            return Err(bad_request());
        }
        // The text the person reviewed is a message like any other: the one size limit (`message_fits`).
        crate::sessions::message_fits(&p.text)?;
        let reviewer = self.known_session_pub(&p.session_id)?;
        let agent = agent_of(&reviewer)
            .ok_or_else(|| crate::handover::denied("handover.not_conversation"))?;
        let Some(target) = self.feedback_target(&reviewer) else {
            return Err(crate::handover::denied("handover.no_target"));
        };
        if !target.can_take_message {
            return Err(crate::handover::denied("handover.no_target"));
        }
        let sent = self.h_session_send(
            conn,
            SessionSendParams {
                session_id: target.session_id.clone(),
                client_message_id: p.client_message_id.clone(),
                text: p.text.clone(),
                attachments: None,
            },
        )?;
        // The message was accepted: the points are handed back, both conversations say so, and the link is stored.
        self.set_feedback(&reviewer.id, &p.item_ids, Some("sent"));
        let to = self.known_session_pub(&target.session_id)?;
        self.store_link(&reviewer, &to);
        let n = p.item_ids.len().to_string();
        let to_agent = shelltown_core::handover::agent_name(to_agent_key(&to));
        let from_agent = shelltown_core::handover::agent_name(agent);
        self.add_notice(
            &reviewer.id,
            Label::with_params(
                "notice.handback_to",
                &[("agent", to_agent.into()), ("n", n.clone().into())],
            ),
            Some(&to.id),
        );
        self.add_notice(
            &to.id,
            Label::with_params(
                "notice.handback_from",
                &[("agent", from_agent.into()), ("n", n.into())],
            ),
            Some(&reviewer.id),
        );
        Ok(HandoverHandBackResult {
            session_id: target.session_id,
            message_id: sent.message_id,
        })
    }

    /// Records one link (the same pair twice changes nothing).
    pub(crate) fn store_link(&mut self, from: &Session, to: &Session) {
        let agent = |s: &Session| agent_of(s).unwrap_or("claude").to_string();
        let title = |s: &Session| s.title.as_deref().map(|t| neutralize_line(t, 200));
        let row = shelltown_store::HandoverRow {
            from_id: from.id.clone(),
            to_id: to.id.clone(),
            at: now_ms(),
            from_agent: agent(from),
            to_agent: agent(to),
            from_title: title(from),
            to_title: title(to),
        };
        self.save_link(row, self.is_demo(&from.id) || self.is_demo(&to.id));
    }
}

fn to_agent_key(s: &Session) -> &'static str {
    agent_of(s).unwrap_or("claude")
}

impl From<Content> for HandoverFeedbackResultContent {
    fn from(c: Content) -> Self {
        match c {
            Content::Conversation => HandoverFeedbackResultContent::Conversation,
            Content::Rollout => HandoverFeedbackResultContent::Rollout,
            Content::TitleOnly => HandoverFeedbackResultContent::TitleOnly,
        }
    }
}

/// The `model` and `effortLevel` of a Claude Code settings file, each kept only when Claude Code would take it.
fn claude_defaults(bytes: Option<&[u8]>) -> ClaudeDefaultsResult {
    let v = bytes
        .and_then(|b| serde_json::from_slice::<serde_json::Value>(b).ok())
        .unwrap_or_default();
    let model = v["model"]
        .as_str()
        .filter(|m| crate::sessions::valid_model(m))
        .map(String::from);
    let effort = match v["effortLevel"].as_str() {
        Some("low") => Some(ClaudeDefaultsResultEffort::Low),
        Some("medium") => Some(ClaudeDefaultsResultEffort::Medium),
        Some("high") => Some(ClaudeDefaultsResultEffort::High),
        Some("xhigh") => Some(ClaudeDefaultsResultEffort::Xhigh),
        Some("max") => Some(ClaudeDefaultsResultEffort::Max),
        _ => None,
    };
    ClaudeDefaultsResult { model, effort }
}

/// The model Codex runs when none is passed (issue #104): the configured one when Codex lists it, else the first it lists; and the
/// configured effort when a listed model supports it. Nothing that Codex does not list.
fn codex_defaults(
    models: &[CodexModel],
    (model, effort): (Option<String>, Option<String>),
) -> (Option<String>, Option<String>) {
    let default_model = model
        .filter(|m| models.iter().any(|x| &x.id == m))
        .or_else(|| models.first().map(|m| m.id.clone()));
    let default_effort = effort.filter(|e| models.iter().any(|m| m.efforts.contains(e)));
    (default_model, default_effort)
}

/// The models a simulated Codex offers: the real list is not read in demo mode.
fn demo_models() -> Vec<CodexModel> {
    let efforts = || ["low", "medium", "high"].map(String::from).to_vec();
    vec![
        CodexModel {
            id: "demo-codex-fast".into(),
            name: "Demo Fast".into(),
            efforts: efforts(),
            default_effort: Some("low".into()),
        },
        CodexModel {
            id: "demo-codex-deep".into(),
            name: "Demo Deep".into(),
            efforts: efforts(),
            default_effort: Some("medium".into()),
        },
    ]
}

/// `codex debug models`, with the hardened launcher (no shell, the closed environment of a `codex`, a timeout, a bounded output).
/// `None` when it does not answer in time, fails, or lists nothing. Blocking: on a guard thread only.
fn read_models(bin: &Path, env: &[(String, String)]) -> Option<Vec<CodexModel>> {
    let env: Vec<(&str, &str)> = env.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    let out = run_capture(
        bin,
        &["debug", "models"],
        &env,
        MODELS_WAIT,
        MODELS_MAX_BYTES,
    )
    .ok()?;
    if out.status != Some(0) || out.timed_out {
        return None;
    }
    Some(parse_models(&out.stdout)).filter(|list| !list.is_empty())
}

/// The visible models of `codex debug models`: `models[]` with `slug`, `display_name`, `visibility`, `default_reasoning_level` and
/// `supported_reasoning_levels[].effort`. Anything else is ignored; names and levels are neutralised and bounded.
fn parse_models(bytes: &[u8]) -> Vec<CodexModel> {
    let Ok(v) = serde_json::from_slice::<serde_json::Value>(bytes) else {
        return Vec::new();
    };
    let ok_id = |s: &str| {
        !s.is_empty()
            && s.len() <= 120
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b':' | b'/'))
    };
    let mut out = Vec::new();
    for m in v["models"].as_array().into_iter().flatten() {
        if m["visibility"].as_str().is_some_and(|x| x != "list") {
            continue;
        }
        let Some(id) = m["slug"].as_str().filter(|s| ok_id(s)) else {
            continue;
        };
        let efforts: Vec<String> = m["supported_reasoning_levels"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|l| l["effort"].as_str())
            .filter(|e| !e.is_empty() && e.len() <= 40 && e.bytes().all(|b| b.is_ascii_lowercase()))
            .map(String::from)
            .take(12)
            .collect();
        out.push(CodexModel {
            id: id.to_string(),
            name: neutralize_line(m["display_name"].as_str().unwrap_or(id), 120),
            default_effort: m["default_reasoning_level"]
                .as_str()
                .filter(|e| efforts.iter().any(|x| x == e))
                .map(String::from),
            efforts,
        });
        if out.len() == MODELS_MAX {
            break;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn claude_defaults_keep_only_what_claude_code_takes() {
        let r = claude_defaults(Some(
            br#"{"model":"opus[1m]","effortLevel":"high","other":1}"#,
        ));
        assert_eq!(r.model.as_deref(), Some("opus[1m]"));
        assert_eq!(r.effort, Some(ClaudeDefaultsResultEffort::High));
        let bad = claude_defaults(Some(br#"{"model":"-x; rm","effortLevel":"ultra"}"#));
        assert_eq!((bad.model, bad.effort), (None, None));
        let none = claude_defaults(None);
        assert_eq!((none.model, none.effort), (None, None));
        assert_eq!(claude_defaults(Some(b"not json")).model, None);
    }

    #[test]
    fn the_default_is_the_configured_model_when_listed_else_the_first() {
        let m = |id: &str, efforts: &[&str]| CodexModel {
            id: id.into(),
            name: id.into(),
            efforts: efforts.iter().map(ToString::to_string).collect(),
            default_effort: None,
        };
        let list = [m("a", &["low"]), m("b", &["low", "high"])];
        let some = |s: &str| Some(s.to_string());
        assert_eq!(
            codex_defaults(&list, (some("b"), some("high"))),
            (some("b"), some("high"))
        );
        assert_eq!(
            codex_defaults(&list, (some("gone"), some("ultra"))),
            (some("a"), None)
        );
        assert_eq!(codex_defaults(&list, (None, None)), (some("a"), None));
        assert_eq!(codex_defaults(&[], (some("b"), some("low"))), (None, None));
    }

    #[test]
    fn only_the_listed_models_with_safe_names_and_their_own_efforts_are_kept() {
        let json = serde_json::json!({"models": [
            {"slug": "gpt-6.1-sol", "display_name": "GPT-6.1-Sol", "visibility": "list", "default_reasoning_level": "low",
             "supported_reasoning_levels": [{"effort": "low"}, {"effort": "high"}]},
            {"slug": "hidden-one", "display_name": "Hidden", "visibility": "hide", "supported_reasoning_levels": []},
            {"slug": "bad slug; rm -rf", "display_name": "Bad", "visibility": "list"},
            {"slug": "odd-effort", "display_name": "Odd\u{202e}", "visibility": "list", "default_reasoning_level": "x",
             "supported_reasoning_levels": [{"effort": "Hi gh"}, {"effort": "medium"}]}
        ]});
        let got = parse_models(json.to_string().as_bytes());
        let ids: Vec<&str> = got.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(ids, ["gpt-6.1-sol", "odd-effort"]);
        assert_eq!(got[0].efforts, ["low", "high"]);
        assert_eq!(got[0].default_effort.as_deref(), Some("low"));
        assert_eq!(
            got[1].efforts,
            ["medium"],
            "an effort with odd characters is dropped"
        );
        assert_eq!(
            got[1].default_effort, None,
            "a default Codex does not offer is not kept"
        );
        assert!(!got[1].name.contains('\u{202e}'));
        assert!(parse_models(b"not json").is_empty());
    }

    #[test]
    fn a_path_in_a_log_is_never_absolute_for_a_client() {
        assert_eq!(
            path_ref("/work/shop/src/a.ts", Some("/work/shop")).display,
            "src/a.ts"
        );
        let outside = path_ref("/etc/hosts", Some("/work/shop"));
        assert_eq!(outside.display, "…/etc/hosts");
        assert_eq!(outside.scope, PathRefScope::External);
        assert_eq!(path_ref("src/b.ts", None).scope, PathRefScope::Project);
        // Whole components only: a sibling folder with the same beginning is outside the project.
        assert_eq!(
            path_ref("/work/shop2/a.ts", Some("/work/shop")).scope,
            PathRefScope::External
        );
    }
}
