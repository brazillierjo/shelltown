//! Shelltown's MCP server, the engine's side (issue #90). Claude Code or Codex runs the small helper `shelltown-mcp`, which relays
//! each tool call on the MCP socket; everything is decided here, on the engine's thread:
//! - nothing is served unless the person connected the server with the native gesture (or a setup session they started is alive);
//! - an agent lists and changes the comfort settings of `policy::COMFORT` only, through the same validation as `settings.set`,
//!   within a rate limit, and never one the person changed themselves in the last ten minutes; every change reaches the page as
//!   `mcp.notice`, whose Undo goes back to the value before the agent's first change of the burst;
//! - it reads how many agents work, wait or rest (no name, no path, no content), and may suggest the guided tour or the demo:
//!   a notice with a button the person clicks, since starting either closes the conversation in view and takes the keys;
//! - connecting the server to a CLI, reconnecting or disconnecting it, is a native gesture that shows the exact command lines and
//!   the entry they add or remove; confirmed, the verified CLI runs off this thread (`cli.rs`). Whether it is connected is read
//!   from the CLIs' own files, never by running a CLI;
//! - a setup session is a discussion given the server for itself only (`--mcp-config`, `-c mcp_servers…`): nothing is registered;
//! - a session Shelltown launches gets the server on its command line, this copy's helper, with its four tools run without a
//!   permission prompt, only while the person's consent holds (or for a setup session): the command line's definition wins over
//!   a `shelltown` of the person's in Claude Code's user, local and project scopes (measured on Claude Code 2.1.292,
//!   `tools/cc-probe/tests/t17.py`) and in Codex's user and trusted project configuration (Codex 0.167.1, `t18.py`), so the
//!   pre-approval never reaches another program. The consent governs Shelltown's sessions, the user-wide entry the CLI outside
//!   Shelltown, where it asks as usual.
//!
//! Parts: `policy` (the allow-list, the rate limit, the journal's tally, the texts), `socket` (the helper's socket, its peer and who
//! started it), `cli` (the CLIs' own commands and files).
#[path = "mcp/cli.rs"]
mod cli;
#[path = "mcp/policy.rs"]
mod policy;
#[path = "mcp/socket.rs"]
mod socket;

pub use cli::Cli;
pub use policy::WRITE_EVERY;
pub use socket::start;

use crate::conn::ConnId;
use crate::decisions::helper_text as gt;
use crate::engine::{Audience, Engine, PRINCIPAL};
use crate::gestures::GestureCtx;
use crate::requests::{bad_request, not_available, ReqError, Res};
use crate::settings::{Check, Scope, SettingsState};
use crate::util::now_ms;
use cli::Action;
use serde_json::{json, Value};
use shelltown_core::label::{text_for, Label};
use shelltown_core::protocol::*;
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// The notices kept while no page is connected to show them, for the next one: the last few only.
const PENDING_NOTICES: usize = 4;

/// A read this recent answers the page's request as is: the pane that redraws on `mcp.updated` does not read again in a loop.
const READ_FRESH: Duration = Duration::from_secs(2);

/// What every tool answers while the person has not connected the server.
const NOT_CONNECTED: &str =
    "Shelltown's MCP is not connected: the person connects it in Settings › Claude Code or Codex.";

/// Reads of the CLIs' files and the changes they race with: a read that started before the last change is thrown away.
#[derive(Debug, Default)]
struct Reads {
    gen: u64,
    reading: bool,
    /// When the last read ended.
    at: Option<Instant>,
}

impl Reads {
    /// A read ended a moment ago, or one is in flight: the page's request reads nothing more.
    fn fresh(&self, now: Instant) -> bool {
        self.reading
            || self
                .at
                .is_some_and(|at| now.duration_since(at) < READ_FRESH)
    }
    /// A connection or disconnection ended: what was read before it is stale.
    fn changed(&mut self) {
        self.gen += 1;
    }
    /// A background read may start (none is in flight): the generation it reads.
    fn start(&mut self) -> Option<u64> {
        (!self.reading).then(|| {
            self.reading = true;
            self.gen
        })
    }
    /// The read started at `gen` ended: `true` if what it read is still current, `false` if it must be read again.
    fn ended(&mut self, gen: u64) -> bool {
        self.reading = false;
        self.at = Some(Instant::now());
        gen == self.gen
    }
}

/// One CLI, as the engine knows it.
#[derive(Debug)]
struct CliState {
    connected: McpCliConnected,
    /// The command of a confirmed gesture is running.
    running: bool,
    last: Option<McpCliLast>,
    /// Bumped by every confirmed gesture this CLI carries out: a command that ends gives the consent only if its gesture is still
    /// the person's last word.
    intent: u64,
    /// A disconnection confirmed while a command ran: the consent went at once, the removal runs once that command ends.
    after: Option<McpChange>,
}

impl Default for CliState {
    fn default() -> CliState {
        CliState {
            connected: McpCliConnected::Unknown,
            running: false,
            last: None,
            intent: 0,
            after: None,
        }
    }
}

/// An agent's run of changes of one setting, within `policy::BURST` of the last one.
#[derive(Debug)]
struct Burst {
    /// The value before its first change: what Undo goes back to.
    origin: Value,
    at: Instant,
}

/// The engine's memory of the MCP server.
pub struct McpState {
    writes: policy::Bucket,
    reads: policy::Bucket,
    refused: policy::Tally,
    limited: policy::Tally,
    claude: CliState,
    codex: CliState,
    files: Reads,
    /// The next hosted launch of this CLI is a setup session (`h_mcp_setup` sets it around `session.create`, on this thread).
    setup_next: Option<Cli>,
    /// The setup sessions launched since the engine started: while one runs, the helper's calls are served.
    setup_sessions: HashSet<String>,
    bursts: HashMap<String, Burst>,
    /// When the person last changed a comfort setting themselves.
    held: HashMap<String, Instant>,
    /// Notices no page was connected to show (a change applies without asking: its notice and Undo must reach the person).
    pending: VecDeque<McpNoticeEvent>,
}

impl McpState {
    /// `write_every`: how long the change budget takes to give one change back (`policy::WRITE_EVERY`, from the options).
    pub fn new(write_every: Duration) -> McpState {
        McpState {
            writes: policy::write_bucket(write_every),
            reads: policy::read_bucket(),
            refused: policy::Tally::default(),
            limited: policy::Tally::default(),
            claude: CliState::default(),
            codex: CliState::default(),
            files: Reads::default(),
            setup_next: None,
            setup_sessions: HashSet::new(),
            bursts: HashMap::new(),
            held: HashMap::new(),
            pending: VecDeque::new(),
        }
    }
}

impl McpState {
    /// Forgets the bursts and the person's choices whose time is over: a burst ends `policy::BURST` after its last change, so an
    /// agent's next change starts a new one from the value then in place.
    fn expire(&mut self, now: Instant) {
        self.bursts
            .retain(|_, b| now.saturating_duration_since(b.at) < policy::BURST);
        self.held
            .retain(|_, at| now.saturating_duration_since(*at) < policy::PERSON_HOLD);
    }
}

/// A connection, reconnection or disconnection, as its native gesture showed it: the CLI's verified path and the commands that run.
/// A disconnection with no usable CLI has no path and no command: it withdraws the consent alone.
#[derive(Debug)]
pub struct McpChange {
    cli: Cli,
    action: Action,
    path: Option<PathBuf>,
    commands: Vec<Vec<String>>,
}

/// The helper, next to the engine in the bundle.
fn helper_path() -> Option<String> {
    let path = std::env::current_exe()
        .ok()?
        .parent()?
        .join("shelltown-mcp");
    crate::local::runnable(&path).then(|| path.to_string_lossy().into_owned())
}

/// A client that shows the notices: the app's page, or the same page in a development browser.
fn shows_notices(client_kind: &str) -> bool {
    matches!(client_kind, "host-webview" | "browser-dev")
}

fn reply(id: u64, text: String) -> McpReplyFrame {
    McpReplyFrame {
        id,
        ok: true,
        code: None,
        text,
    }
}

/// The store key of the person's consent for a CLI: written by the confirmed gestures only.
fn allowed_key(cli: Cli) -> &'static str {
    match cli {
        Cli::Claude => "mcp.allowed.claude",
        Cli::Codex => "mcp.allowed.codex",
    }
}

impl Engine {
    // --- What an agent asks, through the helper ----------------------------------------------------------------------

    /// One tool call of an agent. `agent` comes from the signature of the helper's parent, read by the socket's thread.
    pub(crate) fn mcp_call(&mut self, call: McpCallFrame, agent: McpAgent) -> McpReplyFrame {
        let id = call.id;
        if !self.mcp_served(agent) {
            self.mcp_tally_refusal();
            return socket::refusal(id, McpReplyFrameCode::NotConnected, NOT_CONNECTED);
        }
        // What writes or shows the person something takes a token of the small budget; a read, a refusal or a change to the
        // value already in place, one of the large one.
        let writes = match call.tool {
            McpCallFrameTool::ListSettings | McpCallFrameTool::OfficeStatus => false,
            McpCallFrameTool::ChangeSetting => self.mcp_would_write(&call),
            McpCallFrameTool::SuggestTour => true,
        };
        let bucket = if writes {
            &mut self.mcp.writes
        } else {
            &mut self.mcp.reads
        };
        if let Err(wait) = bucket.take(Instant::now()) {
            if let Some(n) = self.mcp.limited.hit(Instant::now()) {
                self.journal("mcp", "mcp.rate_limited", &n.to_string());
            }
            return socket::refusal(
                id,
                McpReplyFrameCode::RateLimited,
                &format!(
                    "Too many calls in a short time: wait about {} seconds, then try again. Nothing was changed.",
                    wait.as_secs().max(1)
                ),
            );
        }
        match call.tool {
            McpCallFrameTool::ListSettings => reply(id, self.mcp_list()),
            McpCallFrameTool::OfficeStatus => reply(id, self.mcp_office()),
            McpCallFrameTool::ChangeSetting => self.mcp_change(id, &call, agent),
            McpCallFrameTool::SuggestTour => self.mcp_suggest(id, call.what.as_deref(), agent),
        }
    }

    /// The person connected the server for the CLI that started the helper (any of them for "an agent"), or a setup session they
    /// started is alive.
    fn mcp_served(&self, agent: McpAgent) -> bool {
        let allowed = match agent {
            McpAgent::ClaudeCode => self.mcp_allowed(Cli::Claude),
            McpAgent::Codex => self.mcp_allowed(Cli::Codex),
            McpAgent::Agent => self.mcp_allowed(Cli::Claude) || self.mcp_allowed(Cli::Codex),
        };
        allowed
            || self
                .mcp
                .setup_sessions
                .iter()
                .any(|sid| self.hosted.procs.contains_key(sid))
    }

    fn mcp_allowed(&self, cli: Cli) -> bool {
        self.store.meta(allowed_key(cli)).ok().flatten().as_deref() == Some("1")
    }

    fn mcp_set_allowed(&mut self, cli: Cli, on: bool) {
        let _ = self
            .store
            .set_meta(allowed_key(cli), if on { "1" } else { "0" });
    }

    /// A refusal: counted, and one summary row a minute in the security journal.
    fn mcp_tally_refusal(&mut self) {
        if let Some(n) = self.mcp.refused.hit(Instant::now()) {
            self.journal("mcp", "mcp.refused", &n.to_string());
        }
    }

    /// How long the person's own choice of this setting still holds.
    fn mcp_held(&self, key: &str) -> Option<Duration> {
        self.mcp
            .held
            .get(key)
            .and_then(|at| policy::PERSON_HOLD.checked_sub(at.elapsed()))
            .filter(|left| !left.is_zero())
    }

    /// The call would change a setting: a key of the allow-list the person has not just chosen, a valid value, not the one in place.
    fn mcp_would_write(&self, call: &McpCallFrame) -> bool {
        let Some(c) = call.key.as_deref().and_then(policy::comfort) else {
            return false;
        };
        let value = policy::read_value(c.kind, &call.value);
        self.mcp_held(c.key).is_none()
            && matches!(
                SettingsState::check(Scope::Principal, c.key, &value),
                Check::Ok
            )
            && self.settings.principal.get(c.key) != Some(&value)
    }

    fn mcp_list(&self) -> String {
        let mut text = String::from(
            "Shelltown's comfort settings and their current values. Show them to the person briefly, ask what to change, then apply each choice with change_setting (key, value): it applies at once, and Shelltown shows the person a notice with Undo.\n",
        );
        for c in policy::COMFORT {
            let current = self
                .settings
                .principal
                .get(c.key)
                .cloned()
                .unwrap_or(Value::Null);
            text.push_str(&format!(
                "- {}, {}: {}{}. {}\n",
                c.key,
                c.label,
                policy::shown(&current),
                policy::meaning(c.kind, &current),
                policy::values_line(c.kind)
            ));
        }
        text.push_str("The person keeps these for themselves; you cannot change them:\n");
        for (what, place) in policy::THE_PERSONS {
            text.push_str(&format!("- {what}: in Shelltown's {place}.\n"));
        }
        text.push_str("Nothing else can be changed from here.");
        text
    }

    fn mcp_office(&self) -> String {
        let (mut working, mut waiting, mut resting) = (0, 0, 0);
        for e in self.sessions.values().filter(|e| !e.session.archived) {
            match e.session.state {
                SessionState::Working | SessionState::Tool => working += 1,
                SessionState::WaitingPermission | SessionState::WaitingAnswer => waiting += 1,
                SessionState::Idle | SessionState::Break | SessionState::Done => resting += 1,
                _ => {}
            }
        }
        policy::status_text(working, waiting, resting, self.demo_status.active)
    }

    fn mcp_change(&mut self, id: u64, call: &McpCallFrame, agent: McpAgent) -> McpReplyFrame {
        let raw_key = call.key.as_deref().unwrap_or("");
        let Some(c) = policy::comfort(raw_key) else {
            self.mcp_tally_refusal();
            return if crate::settings::is_known(raw_key) {
                socket::refusal(
                    id,
                    McpReplyFrameCode::NotAllowed,
                    &format!(
                        "{} is not a comfort setting: an agent cannot change it. Only the person changes it, in Shelltown's Settings. list_settings shows what you can change.",
                        policy::quoted_key(raw_key)
                    ),
                )
            } else {
                socket::refusal(
                    id,
                    McpReplyFrameCode::UnknownKey,
                    &format!(
                        "Unknown setting {}. list_settings shows the ones you can change.",
                        policy::quoted_key(raw_key)
                    ),
                )
            };
        };
        if let Some(left) = self.mcp_held(c.key) {
            self.mcp_tally_refusal();
            return socket::refusal(
                id,
                McpReplyFrameCode::PersonChose,
                &format!(
                    "The person set {} ({}) themselves a moment ago: it stays as they chose for about {} more minutes. Nothing was changed.",
                    c.label,
                    c.key,
                    left.as_secs().div_ceil(60).max(1)
                ),
            );
        }
        let value = policy::read_value(c.kind, &call.value);
        if !matches!(
            SettingsState::check(Scope::Principal, c.key, &value),
            Check::Ok
        ) {
            return socket::refusal(
                id,
                McpReplyFrameCode::InvalidValue,
                &format!(
                    "{} is not a valid value for {} ({}). {} Nothing was changed.",
                    policy::shown(&call.value),
                    c.label,
                    c.key,
                    policy::values_line(c.kind)
                ),
            );
        }
        let previous = self
            .settings
            .principal
            .get(c.key)
            .cloned()
            .unwrap_or(Value::Null);
        let now_text = format!(
            "{}{}",
            policy::shown(&value),
            policy::meaning(c.kind, &value)
        );
        if previous == value {
            return reply(
                id,
                format!("{} ({}) is already {now_text}.", c.label, c.key),
            );
        }
        if self
            .store
            .setting_put("principal", PRINCIPAL, c.key, &value)
            .is_err()
        {
            return socket::refusal(
                id,
                McpReplyFrameCode::Busy,
                "Shelltown could not save the change. Nothing was changed.",
            );
        }
        self.settings.load(Scope::Principal, c.key, value.clone());
        let mut applied = Settings::new();
        applied.insert(c.key.to_string(), value.clone());
        self.settings_followed(&applied);
        // Undo goes back to the value before the first change of this burst, never to a value an agent chose.
        let now = Instant::now();
        self.mcp.expire(now);
        let origin = match self.mcp.bursts.get(c.key) {
            Some(b) => b.origin.clone(),
            None => previous.clone(),
        };
        self.mcp.bursts.insert(
            c.key.to_string(),
            Burst {
                origin: origin.clone(),
                at: now,
            },
        );
        let actor = Actor {
            kind: ActorKind::Engine,
            principal_id: None,
            connection_id: None,
        };
        // The notice first: the page applies the value it carries (it never writes an agent's change back), and the
        // `settings.updated` that follows is then not taken for the person's own change.
        self.mcp_notice(
            Some(&actor),
            McpNoticeEvent {
                agent,
                kind: McpNoticeEventKind::Changed,
                key: Some(c.key.to_string()),
                value,
                previous: origin,
                suggestion: None,
                at: now_ms(),
            },
        );
        self.emit(
            "settings.updated",
            Audience::Principal { except: None },
            Some(&actor),
            &SettingsUpdatedEvent {
                scope: SettingsUpdatedEventScope::Principal,
                values: applied,
            },
        );
        // A real change: five a minute at most (the rate limit), so this row cannot flood the journal.
        self.journal("mcp", "mcp.changed", c.key);
        reply(
            id,
            format!(
                "{} ({}) is now {now_text}. It was {}. Shelltown shows the person a notice with Undo.",
                c.label,
                c.key,
                policy::shown(&previous)
            ),
        )
    }

    /// The person wrote settings themselves (`settings.set` from a page or the Settings window, Undo included): a comfort setting
    /// they changed is not an agent's to change again for a while. Every such write is theirs: the page never writes an agent's
    /// change back (it applies the one `mcp.notice` carries).
    pub(crate) fn mcp_person_wrote(&mut self, applied: &Settings) {
        let now = Instant::now();
        self.mcp.expire(now);
        for key in applied.keys() {
            if policy::comfort(key).is_none() {
                continue;
            }
            self.mcp.bursts.remove(key);
            self.mcp.held.insert(key.clone(), now);
            // A notice still waiting for a page would offer to undo what the person has just chosen.
            self.mcp
                .pending
                .retain(|n| n.key.as_deref() != Some(key.as_str()));
        }
    }

    /// The notice of an agent's change or suggestion, to every page. With none connected, it waits for the next page that
    /// connects (`mcp_notices_to`), the last `PENDING_NOTICES` at most.
    fn mcp_notice(&mut self, actor: Option<&Actor>, notice: McpNoticeEvent) {
        if !self
            .conns
            .values()
            .any(|c| c.ready && shows_notices(&c.client_kind))
        {
            if self.mcp.pending.len() == PENDING_NOTICES {
                self.mcp.pending.pop_front();
            }
            self.mcp.pending.push_back(notice.clone());
        }
        self.emit(
            "mcp.notice",
            Audience::Principal { except: None },
            actor,
            &notice,
        );
    }

    /// A page has just connected: the notices no page could show reach it. `send` false: it resumed, and the replay brought them.
    pub(crate) fn mcp_notices_to(&mut self, conn: ConnId, send: bool) {
        if !self
            .conns
            .get(&conn)
            .is_some_and(|c| shows_notices(&c.client_kind))
        {
            return;
        }
        for notice in std::mem::take(&mut self.mcp.pending) {
            if send {
                self.emit("mcp.notice", Audience::Only(conn), None, &notice);
            }
        }
    }

    fn mcp_suggest(&mut self, id: u64, what: Option<&str>, agent: McpAgent) -> McpReplyFrame {
        let (suggestion, name) = match what.unwrap_or("tour") {
            "tour" => (McpNoticeEventSuggestion::Tour, "the guided tour"),
            "demo" => (McpNoticeEventSuggestion::Demo, "the demo"),
            _ => {
                return socket::refusal(
                    id,
                    McpReplyFrameCode::InvalidValue,
                    "what is \"tour\" or \"demo\". Nothing was suggested.",
                )
            }
        };
        self.mcp_notice(
            None,
            McpNoticeEvent {
                agent,
                kind: McpNoticeEventKind::Suggested,
                key: None,
                value: Value::Null,
                previous: Value::Null,
                suggestion: Some(suggestion),
                at: now_ms(),
            },
        );
        reply(
            id,
            format!("Shelltown shows the person a notice suggesting {name}, with a Start button. Nothing starts until they click it."),
        )
    }

    // --- The page's requests ------------------------------------------------------------------------------------------

    /// The state; with `read`, the CLIs' files are read first (Settings' panes). The first-launch card never reads them.
    pub(crate) fn h_mcp_status(
        &mut self,
        _conn: ConnId,
        p: McpStatusParams,
    ) -> Res<McpStatusResult> {
        if p.read == Some(true) {
            self.mcp_read_now();
        }
        Ok(McpStatusResult {
            status: self.mcp_status(),
        })
    }

    pub(crate) fn h_mcp_connect(&mut self, conn: ConnId, p: McpConnectParams) -> Res<NeedsGesture> {
        let cli = match p.agent {
            McpConnectParamsAgent::Claude => Cli::Claude,
            McpConnectParamsAgent::Codex => Cli::Codex,
        };
        let action = match p.action {
            McpConnectParamsAction::Connect => Action::Connect,
            McpConnectParamsAction::Disconnect => Action::Disconnect,
            McpConnectParamsAction::Reconnect => Action::Reconnect,
        };
        // Withdrawing the consent is never refused: while a command runs, the removal follows it (`finish_mcp`).
        if action != Action::Disconnect && self.mcp_cli(cli).running {
            return Err(ReqError::because(
                ErrorCode::NotAvailable,
                Some(Label::new("mcp.busy")),
            ));
        }
        // A disconnection needs no CLI: with none usable (not found, not verified, Codex turned off), the gesture withdraws the
        // consent alone and runs nothing. A request waiting for the signature check waits for it, as any other.
        let path = match self.mcp_cli_path(cli) {
            Ok(path) => Some(path),
            Err(e)
                if action != Action::Disconnect
                    || self.runs.is_parked()
                    || !self.mcp_allowed(cli) =>
            {
                return Err(e)
            }
            Err(_) => None,
        };
        let helper = helper_path().ok_or_else(not_available)?;
        if action != Action::Disconnect && cli::vanishing_place(&helper) {
            return Err(ReqError::because(
                ErrorCode::NotAvailable,
                Some(Label::new("mcp.move_app")),
            ));
        }
        let extra = cli::helper_args(&self.mcp_socket());
        let already = self.mcp_cli(cli).connected == McpCliConnected::Yes;
        let commands = if path.is_some() {
            cli::commands(cli, action, already, &helper, &extra)
        } else {
            Vec::new()
        };
        // As a shell would read it; a part no quote can hold is shown as is, made visible with the rest of the field.
        let quote =
            |a: &str| crate::open_elsewhere::shell_quote(a).unwrap_or_else(|| a.to_string());
        let program = path
            .as_ref()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default();
        let line = |args: &[String]| {
            std::iter::once(program.clone())
                .chain(args.iter().cloned())
                .map(|a| {
                    if a.bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"-_./".contains(&b))
                    {
                        a
                    } else {
                        quote(&a)
                    }
                })
                .collect::<Vec<_>>()
                .join(" ")
        };
        let file = match cli {
            Cli::Claude if self.o.set_config_dir => self
                .o
                .claude_home
                .join(".claude.json")
                .to_string_lossy()
                .into_owned(),
            Cli::Claude => "~/.claude.json".into(),
            Cli::Codex => "~/.codex/config.toml".into(),
        };
        let field = |path: &str, value: String| DisplayField {
            path: gt(path, &[]),
            type_: DisplayFieldType::String,
            value: crate::strict::visible(&value).0,
            flagged: None,
        };
        let mut fields: Vec<DisplayField> = commands
            .iter()
            .enumerate()
            .map(|(i, args)| {
                field(
                    if i == 0 {
                        "gx.mcp.path_runs"
                    } else {
                        "gx.mcp.path_then"
                    },
                    line(args),
                )
            })
            .collect();
        fields.push(field("gx.mcp.path_file", file));
        if action == Action::Disconnect {
            if !commands.is_empty() {
                fields.push(field(
                    "gx.mcp.path_removes",
                    gt("gx.mcp.removes", &[("name", cli::NAME)]),
                ));
            }
        } else {
            if !commands.is_empty() {
                fields.push(field(
                    "gx.mcp.path_adds",
                    cli::entry_text(cli, &helper, &extra),
                ));
            }
            fields.push(field(
                "gx.mcp.path_lets",
                gt("gx.mcp.lets", &[("cli", cli.name())]),
            ));
        }
        let (kind, title) = match action {
            Action::Connect => (GestureKind::McpConnect, "gx.mcp.connect.title"),
            Action::Reconnect => (GestureKind::McpConnect, "gx.mcp.reconnect.title"),
            Action::Disconnect => (GestureKind::McpDisconnect, "gx.mcp.disconnect.title"),
        };
        let body = match commands.len() {
            0 if action == Action::Disconnect => "gx.mcp.body_consent",
            0 => "gx.mcp.body_none",
            1 => "gx.mcp.body",
            _ => "gx.mcp.body_two",
        };
        self.start_gesture(
            conn,
            kind,
            &gt(title, &[("cli", cli.name())]),
            &gt(body, &[("cli", cli.name())]),
            fields,
            false,
            GestureCtx::Mcp(Box::new(McpChange {
                cli,
                action,
                path,
                commands,
            })),
            None,
        )
    }

    pub(crate) fn h_mcp_setup(&mut self, conn: ConnId, p: McpSetupParams) -> Res<McpSetupResult> {
        if p.idempotency_key.len() < 8 || p.idempotency_key.len() > 60 {
            return Err(bad_request());
        }
        let (cli, agent) = match p.agent {
            McpSetupParamsAgent::Claude => (Cli::Claude, "claude"),
            McpSetupParamsAgent::Codex => (Cli::Codex, "codex"),
        };
        self.mcp_cli_path(cli)?;
        // A setup session is a real CLI's: never while the demo runs, unless the test build's `claude` is the bench's.
        if self.demo_status.active && !(cli == Cli::Claude && self.mcp_on_bench()) {
            return Err(ReqError::because(
                ErrorCode::NotAvailable,
                Some(Label::new("mcp.setup_demo")),
            ));
        }
        helper_path().ok_or_else(not_available)?;
        let locale = self.settings.locale();
        let text = |code: &str| text_for(code, None, locale).unwrap_or_default();
        let params: SessionCreateParams = serde_json::from_value(json!({
            "source": "discussion",
            "agent": agent,
            "idempotencyKey": format!("mcp-{}", p.idempotency_key),
            "prompt": text("mcp.setup.prompt"),
            "title": text("mcp.setup.title"),
        }))
        .map_err(|_| bad_request())?;
        self.mcp.setup_next = Some(cli);
        let created = self.h_session_create(conn, params);
        self.mcp.setup_next = None;
        match created? {
            SessionCreateResult::Created(c) => Ok(McpSetupResult { session: c.session }),
            SessionCreateResult::NeedsGesture(_) => Err(not_available()),
        }
    }

    // --- The gesture, the CLIs' configuration, a setup session's launch ----------------------------------------------

    /// A confirmed connection, reconnection or disconnection: the person's consent changes, the verified CLI runs off this thread,
    /// and `mcp.updated` tells how it ended.
    pub(crate) fn finish_mcp(&mut self, change: McpChange) -> bool {
        let cli = change.cli;
        let action = change.action;
        if self.mcp_cli(cli).running {
            if action != Action::Disconnect {
                // Another command of this CLI runs (the pane says so): nothing changes.
                return false;
            }
            // The person's last word: the consent goes at once, and no command still running may give it back; the removal
            // runs once that command ends.
            self.mcp_set_allowed(cli, false);
            self.mcp_cli_mut(cli).intent += 1;
            self.mcp_cli_mut(cli).after = Some(change);
            self.mcp_announce(None);
            return true;
        }
        let state = self.mcp_cli_mut(cli);
        state.intent += 1;
        let intent = state.intent;
        let env = self.mcp_env();
        let McpChange { path, commands, .. } = change;
        // The person's disconnection takes effect at once, whatever the CLI then says.
        if action == Action::Disconnect {
            self.mcp_set_allowed(cli, false);
        }
        let Some(path) = path else {
            // No usable CLI: the consent alone was withdrawn, the entry stays where it is.
            self.mcp_finished(cli, action, true, false);
            return true;
        };
        // The file the gesture showed is the one that runs: a `claude` replaced since its signature was verified is not run.
        if cli == Cli::Claude && !self.claude_cached(&path) {
            if action == Action::Disconnect {
                // The consent is withdrawn all the same; the removal did not run.
                self.mcp_finished(cli, action, false, false);
                return true;
            }
            return false;
        }
        if commands.is_empty() {
            // The entry is already this copy's: the gesture is the person's consent alone.
            self.mcp_set_allowed(cli, true);
            self.mcp_finished(cli, action, true, false);
            return true;
        }
        let first_may_fail = action == Action::Reconnect;
        // Its own domain of the guard: a status read or the other CLI's command never makes this one refused as stuck.
        let domain = PathBuf::from(match cli {
            Cli::Claude => "/shelltown-mcp-claude/run",
            Cli::Codex => "/shelltown-mcp-codex/run",
        });
        // And still that file right before it runs, off this thread (`still_verified`).
        let expected = (cli == Cli::Claude)
            .then(|| self.claude_identity(&path))
            .flatten();
        let sent = self.guard.submit(
            format!("mcp:{}", cli.name()),
            &domain,
            move || {
                crate::local::still_verified(&path, expected.as_ref())
                    && cli::run_all(&path, &commands, &env, first_may_fail)
            },
            move |e: &mut Engine, ran| {
                let ok = ran == Some(true);
                // A disconnection confirmed since takes precedence: this command no longer gives the consent.
                if ok && action != Action::Disconnect && e.mcp_cli(cli).intent == intent {
                    e.mcp_set_allowed(cli, true);
                }
                e.mcp_finished(cli, action, ok, true);
                if let Some(next) = e.mcp_cli_mut(cli).after.take() {
                    e.finish_mcp(next);
                }
            },
        );
        let started = matches!(sent, crate::guard::Submit::Accepted);
        if started {
            self.mcp_cli_mut(cli).running = true;
            self.mcp_announce(None);
        }
        started
    }

    /// A gesture ended: what the CLI now holds (`ran`: a command ran on its file), the result kept for Settings, and a new read of
    /// its files.
    fn mcp_finished(&mut self, cli: Cli, action: Action, ok: bool, ran: bool) {
        let state = self.mcp_cli_mut(cli);
        state.running = false;
        if ok && ran {
            state.connected = if action == Action::Disconnect {
                McpCliConnected::No
            } else {
                McpCliConnected::Yes
            };
        }
        let last_action = match action {
            Action::Connect => McpCliLastAction::Connect,
            Action::Disconnect => McpCliLastAction::Disconnect,
            Action::Reconnect => McpCliLastAction::Reconnect,
        };
        state.last = Some(McpCliLast {
            action: last_action,
            ok,
            reason: (!ok).then(|| Label::new("mcp.cli_failed")),
            at: now_ms(),
        });
        self.journal(
            "mcp",
            if ok {
                "mcp.registered"
            } else {
                "mcp.register_failed"
            },
            cli.name(),
        );
        self.mcp.files.changed();
        let result = McpUpdatedEventResult {
            agent: match cli {
                Cli::Claude => McpUpdatedEventResultAgent::Claude,
                Cli::Codex => McpUpdatedEventResultAgent::Codex,
            },
            action: match action {
                Action::Connect => McpUpdatedEventResultAction::Connect,
                Action::Disconnect => McpUpdatedEventResultAction::Disconnect,
                Action::Reconnect => McpUpdatedEventResultAction::Reconnect,
            },
            ok,
            reason: (!ok).then(|| Label::new("mcp.cli_failed")),
        };
        self.mcp_announce(Some(result));
        // What the CLI's file now says, read again: a read already in flight is thrown away when it ends.
        self.mcp_read_later();
    }

    fn mcp_announce(&mut self, result: Option<McpUpdatedEventResult>) {
        let status = self.mcp_status();
        self.emit(
            "mcp.updated",
            Audience::All,
            None,
            &McpUpdatedEvent { status, result },
        );
    }

    /// The arguments a hosted CLI's launch gets: Shelltown's server, defined on the command line as this copy's helper, with its
    /// four tools run without asking (`cli::claude_session_args`, `cli::codex_session_args`), for a setup session (the one being
    /// created now, or one resumed later) and, while the person's consent for this CLI holds, for every session Shelltown
    /// launches of it. Nothing otherwise: never an allow rule for a server Shelltown did not define itself, and nothing written
    /// to the CLI's configuration.
    pub(crate) fn mcp_session_args(&mut self, sid: &str, cli: Cli) -> Vec<String> {
        let key = format!("mcp.setup.{sid}");
        let setup = if self.mcp.setup_next == Some(cli) {
            self.mcp.setup_next = None;
            let _ = self.store.set_meta(&key, cli.name());
            true
        } else {
            self.store.meta(&key).ok().flatten().as_deref() == Some(cli.name())
        };
        if !setup && !self.mcp_allowed(cli) {
            return Vec::new();
        }
        let Some(helper) = helper_path() else {
            return Vec::new();
        };
        if setup {
            self.mcp.setup_sessions.insert(sid.to_string());
        }
        let extra = cli::helper_args(&self.mcp_socket());
        match cli {
            // A setup session keeps the person's other servers out; any other keeps them.
            Cli::Claude => cli::claude_session_args(&helper, &extra, setup),
            Cli::Codex => cli::codex_session_args(&helper, &extra),
        }
    }

    fn mcp_socket(&self) -> PathBuf {
        self.o.data_dir.join("run").join("mcp.sock")
    }

    /// The test build's `claude` talks to the bench's fake API, not to an account: its address comes from `--claude-env`, an
    /// option only the test build has (`tools/cc-probe`).
    fn mcp_on_bench(&self) -> bool {
        cfg!(feature = "test-tools")
            && self
                .o
                .claude_env
                .iter()
                .any(|(k, _)| k == "ANTHROPIC_BASE_URL")
    }

    /// The CLI's path, verified: `claude` carries its publisher's signature; Codex is turned on in Settings.
    fn mcp_cli_path(&mut self, cli: Cli) -> Res<PathBuf> {
        match cli {
            // Found and carrying its publisher's signature: the check runs off this thread, the request waits for it (`runs.rs`).
            Cli::Claude => self.claude_usable(),
            Cli::Codex => {
                if !self.settings.engine_bool("adapters.codex.enabled", true) {
                    return Err(ReqError::new(ErrorCode::AdapterUnavailable));
                }
                self.codex_ready()
            }
        }
    }

    /// What `mcp add` and `remove` run with: the closed environment of before, without the person's login-shell environment nor
    /// their own variables (the command only writes the CLI's configuration; no agent runs in it).
    fn mcp_env(&self) -> Vec<(String, String)> {
        crate::sessions::proc_env(&self.o, &self.extra_path(), None)
    }

    fn mcp_cli(&self, cli: Cli) -> &CliState {
        match cli {
            Cli::Claude => &self.mcp.claude,
            Cli::Codex => &self.mcp.codex,
        }
    }

    fn mcp_cli_mut(&mut self, cli: Cli) -> &mut CliState {
        match cli {
            Cli::Claude => &mut self.mcp.claude,
            Cli::Codex => &mut self.mcp.codex,
        }
    }

    fn mcp_status(&mut self) -> McpStatus {
        let codex_on = self.settings.engine_bool("adapters.codex.enabled", true);
        let claude = self.resolve_claude().is_some();
        let codex = codex_on && self.codex_ready().is_ok();
        let real = !self.demo_status.active;
        let reading = self.mcp.files.reading;
        let view =
            |state: &CliState, enabled: bool, found: bool, allowed: bool, setup: bool| McpCli {
                enabled,
                found,
                connected: state.connected,
                reading,
                allowed,
                running: state.running,
                last: state.last.clone(),
                setup,
            };
        McpStatus {
            claude: view(
                &self.mcp.claude,
                true,
                claude,
                self.mcp_allowed(Cli::Claude),
                claude && (!self.demo_status.active || self.mcp_on_bench()),
            ),
            codex: view(
                &self.mcp.codex,
                codex_on,
                codex,
                self.mcp_allowed(Cli::Codex),
                codex && real,
            ),
        }
    }

    /// Where the CLIs keep their configuration, and the helper an entry must name to be this copy's.
    fn mcp_files(&self) -> Option<(PathBuf, PathBuf, String)> {
        let home = PathBuf::from(&self.o.home);
        let claude_json = if self.o.set_config_dir {
            self.o.claude_home.join(".claude.json")
        } else {
            home.join(".claude.json")
        };
        Some((
            claude_json,
            home.join(".codex").join("config.toml"),
            helper_path()?,
        ))
    }

    /// Starts a read of the CLIs' files, unless one ended a moment ago or is in flight: the request is answered at once with what
    /// is known (`reading`), and `mcp.updated` brings what the files say.
    fn mcp_read_now(&mut self) {
        if !self.mcp.files.fresh(Instant::now()) {
            self.mcp_read_later();
        }
    }

    /// Reads the CLIs' files off this thread; `mcp.updated` follows a change. A read that started before the last connection or
    /// disconnection ended is thrown away and another one runs.
    fn mcp_read_later(&mut self) {
        let Some((claude_json, codex_toml, helper)) = self.mcp_files() else {
            return;
        };
        let Some(gen) = self.mcp.files.start() else {
            // One is in flight: when it ends, a change since makes it read again.
            return;
        };
        let at = claude_json.clone();
        let sent = self.guard.submit(
            "mcp:read".into(),
            &at,
            move || cli::read_both(&claude_json, &codex_toml, &helper),
            move |e: &mut Engine, found| {
                if !e.mcp.files.ended(gen) {
                    return e.mcp_read_later();
                }
                if let Some(found) = found {
                    e.mcp_apply(found);
                }
                // Said even when nothing changed: the pane showed "Checking…" while it ran.
                e.mcp_announce(None);
            },
        );
        if !matches!(sent, crate::guard::Submit::Accepted) {
            self.mcp.files.ended(gen);
        }
    }

    /// What the files say now.
    fn mcp_apply(&mut self, (claude, codex): (McpCliConnected, McpCliConnected)) {
        self.mcp.claude.connected = claude;
        self.mcp.codex.connected = codex;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A burst ends two minutes after its last change, the person's choice after ten.
    #[test]
    fn bursts_and_the_persons_choices_expire() {
        let mut m = McpState::new(WRITE_EVERY);
        let t0 = Instant::now();
        m.bursts.insert(
            "ui.ambiance".into(),
            Burst {
                origin: json!("auto"),
                at: t0,
            },
        );
        m.held.insert("motion.mode".into(), t0);
        m.expire(t0 + policy::BURST - Duration::from_millis(1));
        assert!(m.bursts.contains_key("ui.ambiance"));
        m.expire(t0 + policy::BURST);
        assert!(m.bursts.is_empty(), "the burst is over");
        assert!(m.held.contains_key("motion.mode"));
        m.expire(t0 + policy::PERSON_HOLD);
        assert!(m.held.is_empty());
    }

    /// A read that started before a connection ended says what was true before it: thrown away, and another one runs.
    #[test]
    fn a_read_older_than_the_last_change_is_read_again() {
        let mut r = Reads::default();
        let first = r.start().unwrap();
        assert!(r.start().is_none(), "one read at a time");
        r.changed();
        assert!(!r.ended(first), "stale: read again");
        let second = r.start().unwrap();
        assert!(
            r.fresh(Instant::now()),
            "in flight: the page's request reads nothing more"
        );
        assert!(r.ended(second), "current: applied");
        let now = Instant::now();
        assert!(r.fresh(now), "just ended");
        assert!(!r.fresh(now + READ_FRESH), "read again later");
    }
}
