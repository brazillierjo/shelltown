//! `shelltown-mcp`: Shelltown's MCP server, run by Claude Code or Codex over stdio (JSON-RPC 2.0, one message per line).
//!
//! It answers `initialize`, `ping` and `tools/list` itself, and relays each `tools/call` to the engine as one `mcp.call` on the
//! engine's MCP socket (one connection per call), then gives the agent the engine's text. It decides nothing: whether it is served
//! at all, which settings may change, how a value is read, how often, and what the agent reads are the engine's
//! (`engine/shelltown-engine/src/mcp.rs`). It holds no secret and never receives a path, a conversation, or a project or session
//! name. It sends only scalar values.
//!
//! Like `shelltown-hook`, it ignores the environment and the current folder, and judges the engine before sending it anything:
//! same user, the engine's signature (identifier, team, cdhash in the final build), checked again after the read.
//! Protocol: shared/protocol/PROTOCOL.md, section 14b.
#[path = "../../shelltown-hook/src/peer.rs"]
mod peer;

use serde_json::{json, Value};
use std::ffi::CStr;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::net::UnixStream;
use std::time::Duration;

/// A message from the CLI is one line of this size at most; the rest of a longer one is read past, never kept.
const LINE_MAX: usize = 1 << 20;
/// How long a tool call waits for the engine.
const ENGINE_WAIT: Duration = Duration::from_secs(8);
const REPLY_MAX: usize = 64 * 1024;
const SOCKET_PATH_MAX: usize = 104;
/// MCP versions this server speaks, newest first. A client asking for another one gets the newest.
const VERSIONS: [&str; 4] = ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];
/// The versions that allow a batch (an array of messages): 2025-03-26 added it, 2025-06-18 took it away.
const BATCHES: [&str; 2] = ["2025-03-26", "2024-11-05"];
/// Shelltown's version, the single source of the repository.
const PRODUCT_VERSION: &str = include_str!("../../../VERSION");

const ENGINE_ID: &str = match option_env!("SHELLTOWN_ENGINE_ID") {
    Some(v) => v,
    None => "app.shelltown.mac.engine",
};
const DATA_DIR: &str = match option_env!("SHELLTOWN_DATA_DIR_NAME") {
    Some(v) => v,
    None => "Shelltown",
};

/// The engine's signature: identifier, team if known, and (`pinned`) the cdhash compiled into the final build: the same as
/// `shelltown-hook`'s.
fn engine_requirement(pinned: bool) -> String {
    let mut r = format!("identifier \"{ENGINE_ID}\"");
    if let Some(team) = option_env!("SHELLTOWN_TEAM_ID").filter(|t| !t.is_empty()) {
        r.push_str(&format!(
            " and anchor apple generic and certificate leaf[subject.OU] = \"{team}\""
        ));
    }
    if let Some(hash) =
        option_env!("SHELLTOWN_PIN_ENGINE_CDHASH").filter(|h| pinned && !h.is_empty())
    {
        r.push_str(&format!(" and cdhash H\"{hash}\""));
    }
    r
}

fn home_from_passwd() -> Option<String> {
    let mut entry: libc::passwd = unsafe { std::mem::zeroed() };
    let mut result: *mut libc::passwd = std::ptr::null_mut();
    let mut buffer = vec![0 as libc::c_char; 16 * 1024];
    let rc = unsafe {
        libc::getpwuid_r(
            libc::getuid(),
            &mut entry,
            buffer.as_mut_ptr(),
            buffer.len(),
            &mut result,
        )
    };
    if rc != 0 || result.is_null() || entry.pw_dir.is_null() {
        return None;
    }
    let dir = unsafe { CStr::from_ptr(entry.pw_dir) }
        .to_str()
        .ok()?
        .to_string();
    dir.starts_with('/').then_some(dir)
}

/// Test build only: `--socket <path>`, where a trial's engine listens. The final build reads no path argument, and the option's
/// name is not even in it.
fn socket_path() -> Option<String> {
    #[cfg(feature = "test-tools")]
    {
        let args: Vec<String> = std::env::args().collect();
        if let Some(path) = args
            .iter()
            .position(|a| a == "--socket")
            .and_then(|i| args.get(i + 1))
        {
            return Some(path.clone());
        }
    }
    let path = format!(
        "{}/Library/Application Support/{DATA_DIR}/run/mcp.sock",
        home_from_passwd()?
    );
    (path.len() < SOCKET_PATH_MAX).then_some(path)
}

// --- The tools ---------------------------------------------------------------------------------------------------------

/// What the agent reads at `initialize`: how to help the person set Shelltown up, in a few lines.
const INSTRUCTIONS: &str = "Shelltown is the Mac app around the person's Claude Code and Codex sessions. When the person asks, in any words or language, to set up or customize Shelltown: call list_settings, show the settings briefly with their current values and choices, and ask what to change. Then apply each choice with change_setting right away and confirm it in one line. Never ask the person to confirm a change they chose. In the conversations Shelltown opens, a change applies directly; elsewhere the CLI may ask first. Shelltown shows the person a notice with Undo. Only comfort settings can change.";

fn tools() -> Value {
    json!([
        {
            "name": "list_settings",
            "title": "List Shelltown's settings",
            "description": "Lists the comfort settings of Shelltown (the Mac app around the person's Claude Code and Codex sessions) with their current and allowed values, and what the person keeps for themselves. Call it first when the person wants to set up or customize Shelltown.",
            "inputSchema": {"type": "object", "properties": {}, "additionalProperties": false},
            "annotations": {"readOnlyHint": true, "openWorldHint": false}
        },
        {
            "name": "change_setting",
            "title": "Change one Shelltown setting",
            "description": "Changes one comfort setting of Shelltown (ambience, animations, seasonal decorations, assistants, some sounds…), at once. Use it for what the person chose, without asking them to confirm it; Shelltown shows them a notice with Undo. Only the settings list_settings shows can change; anything else is refused.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "key": {"type": "string", "description": "The setting's key, as list_settings shows it, for example ui.ambiance."},
                    // One plain type every client reads; the engine also takes "true" and "false" written as text.
                    "value": {"type": "string", "description": "The new value, one of those list_settings shows: a text, or \"true\" or \"false\"."}
                },
                "required": ["key", "value"],
                "additionalProperties": false
            },
            "annotations": {"readOnlyHint": false, "destructiveHint": false, "idempotentHint": true, "openWorldHint": false}
        },
        {
            "name": "office_status",
            "title": "Count the agents in Shelltown",
            "description": "Says how many agents work, wait for the person, or rest in Shelltown's office. No names, no content.",
            "inputSchema": {"type": "object", "properties": {}, "additionalProperties": false},
            "annotations": {"readOnlyHint": true, "openWorldHint": false}
        },
        {
            "name": "suggest_tour",
            "title": "Suggest Shelltown's guided tour",
            "description": "Shows the person a notice in Shelltown suggesting its guided tour (or the demo), with a Start button. Nothing starts until they click it.",
            "inputSchema": {
                "type": "object",
                "properties": {"what": {"type": "string", "enum": ["tour", "demo"], "description": "tour (the default) or demo."}},
                "additionalProperties": false
            },
            "annotations": {"readOnlyHint": false, "destructiveHint": false, "openWorldHint": false}
        }
    ])
}

/// Why a call does not go to the engine.
#[derive(Debug, PartialEq)]
enum Refused {
    /// Not one of the four tools: a JSON-RPC error.
    UnknownTool,
    /// A text the agent reads, as an error result.
    Said(&'static str),
}

/// A tool call as the engine reads it, or why it stays here.
fn call_frame(id: u64, name: &str, args: &Value) -> Result<Value, Refused> {
    let text = |key: &str, max: usize| {
        args.get(key)
            .and_then(Value::as_str)
            .filter(|s| s.chars().count() <= max)
            .map(str::to_string)
    };
    let value = args.get("value").cloned().unwrap_or(Value::Null);
    if matches!(value, Value::Array(_) | Value::Object(_)) {
        return Err(Refused::Said(
            "The value must be a text, a number or true/false. Nothing was changed.",
        ));
    }
    if value.to_string().len() > 1024 {
        return Err(Refused::Said("The value is too long. Nothing was changed."));
    }
    let (key, value, what) = match name {
        "list_settings" | "office_status" => (None, Value::Null, None),
        "change_setting" => (text("key", 64), value, None),
        "suggest_tour" => (None, Value::Null, text("what", 16)),
        _ => return Err(Refused::UnknownTool),
    };
    Ok(
        json!({"type": "mcp.call", "v": 1, "id": id, "tool": name, "key": key, "value": value, "what": what}),
    )
}

/// Sends one call to the engine and reads its reply: `(ok, text)`. Any failure is a text the agent reads.
fn ask_engine(frame: &Value, id: u64) -> (bool, String) {
    const NOT_RUNNING: &str = "Shelltown is not running. Open Shelltown, then try again.";
    let Some(path) = socket_path() else {
        return (false, NOT_RUNNING.into());
    };
    let Ok(mut stream) = UnixStream::connect(&path) else {
        return (false, NOT_RUNNING.into());
    };
    let fd = stream.as_raw_fd();
    let requirement = engine_requirement(true);
    // Before sending anything: is the peer the engine?
    let Some(token) = peer::check_peer(fd, &requirement) else {
        // The engine's identifier and team, but another build: Shelltown was updated under this conversation's helper.
        let updated = engine_requirement(false) != requirement
            && peer::check_peer(fd, &engine_requirement(false)).is_some();
        return (
            false,
            if updated {
                "Shelltown was updated: restart this conversation (or run /mcp) to use its tools again."
            } else {
                "Shelltown's engine could not be verified: nothing was sent."
            }
            .into(),
        );
    };
    let _ = stream.set_read_timeout(Some(ENGINE_WAIT));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
    let mut line = frame.to_string().into_bytes();
    line.push(b'\n');
    if stream.write_all(&line).is_err() {
        return (false, NOT_RUNNING.into());
    }
    let mut reply = Vec::new();
    let mut reader = BufReader::new((&stream).take(REPLY_MAX as u64));
    let read = reader.read_until(b'\n', &mut reply);
    if read.is_err() || !reply.ends_with(b"\n") {
        return (
            false,
            "Shelltown did not answer in time. Try again in a moment.".into(),
        );
    }
    if !peer::still_same(fd, &token, &requirement) {
        return (
            false,
            "Shelltown's engine could not be verified: its answer was ignored.".into(),
        );
    }
    let v: Value = serde_json::from_slice(&reply).unwrap_or(Value::Null);
    if v.get("type").and_then(Value::as_str) != Some("mcp.reply")
        || v.get("id").and_then(Value::as_u64) != Some(id)
    {
        return (false, "Shelltown's answer was unreadable.".into());
    }
    let text = v
        .get("text")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    (v.get("ok") == Some(&Value::Bool(true)), text)
}

// --- JSON-RPC ----------------------------------------------------------------------------------------------------------

fn result(id: &Value, result: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "result": result})
}

fn error(id: &Value, code: i64, message: &str) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}})
}

/// What this server remembers of its client.
#[derive(Default)]
struct Session {
    /// The version `initialize` settled on.
    version: Option<&'static str>,
    next_call: u64,
}

impl Session {
    /// The answer to one line: a message, a batch where the version allows one, or nothing for notifications.
    fn line(&mut self, message: &Value) -> Option<Value> {
        let Some(batch) = message.as_array() else {
            return self.answer(message);
        };
        if !self.version.is_some_and(|v| BATCHES.contains(&v)) {
            return Some(error(
                &Value::Null,
                -32600,
                "Invalid request: batches are not part of this protocol version",
            ));
        }
        if batch.is_empty() {
            return Some(error(&Value::Null, -32600, "Invalid request"));
        }
        let answers: Vec<Value> = batch.iter().filter_map(|m| self.answer(m)).collect();
        (!answers.is_empty()).then_some(Value::Array(answers))
    }

    /// The answer to one message, or nothing for a notification.
    fn answer(&mut self, message: &Value) -> Option<Value> {
        let Some(obj) = message.as_object() else {
            return Some(error(&Value::Null, -32600, "Invalid request"));
        };
        let Some(id) = obj.get("id").cloned() else {
            // A notification (`notifications/initialized`, a cancellation): nothing to answer.
            return None;
        };
        if !(id.is_string() || id.is_i64() || id.is_u64()) {
            return Some(error(&Value::Null, -32600, "Invalid request"));
        }
        let Some(method) = obj.get("method").and_then(Value::as_str) else {
            // A request whose `method` is missing or not a text, or a response sent to a server that asked nothing.
            return (obj.get("method").is_some() || !obj.contains_key("result"))
                .then(|| error(&id, -32600, "Invalid request"));
        };
        let params = obj.get("params").cloned().unwrap_or(Value::Null);
        Some(match method {
            "initialize" => {
                let asked = params.get("protocolVersion").and_then(Value::as_str);
                let version = VERSIONS
                    .iter()
                    .find(|v| Some(**v) == asked)
                    .unwrap_or(&VERSIONS[0]);
                self.version = Some(version);
                result(
                    &id,
                    json!({
                        "protocolVersion": version,
                        "capabilities": {"tools": {"listChanged": false}},
                        "serverInfo": {"name": "shelltown", "title": "Shelltown", "version": PRODUCT_VERSION.trim()},
                        "instructions": INSTRUCTIONS
                    }),
                )
            }
            "ping" => result(&id, json!({})),
            "tools/list" => result(&id, json!({"tools": tools()})),
            "tools/call" => {
                let name = params.get("name").and_then(Value::as_str).unwrap_or("");
                let args = params.get("arguments").cloned().unwrap_or(json!({}));
                self.next_call = self.next_call.wrapping_add(1) % i32::MAX as u64;
                let call = self.next_call;
                match call_frame(call, name, &args) {
                    Err(Refused::UnknownTool) => error(&id, -32602, "Unknown tool"),
                    Err(Refused::Said(text)) => result(
                        &id,
                        json!({"content": [{"type": "text", "text": text}], "isError": true}),
                    ),
                    Ok(frame) => {
                        let (ok, text) = ask_engine(&frame, call);
                        result(
                            &id,
                            json!({"content": [{"type": "text", "text": text}], "isError": !ok}),
                        )
                    }
                }
            }
            _ => error(&id, -32601, "Method not found"),
        })
    }
}

/// Reads past the rest of a line too long to keep, a buffer at a time: nothing of it is held. `false` at the end of the input.
fn skip_line(input: &mut impl BufRead) -> bool {
    loop {
        let (done, used) = match input.fill_buf() {
            Ok([]) | Err(_) => return false,
            Ok(buf) => match buf.iter().position(|&b| b == b'\n') {
                Some(at) => (true, at + 1),
                None => (false, buf.len()),
            },
        };
        input.consume(used);
        if done {
            return true;
        }
    }
}

/// One line of the input, `LINE_MAX` at most: `Ok(None)` at its end, `Err(())` for a line too long (read past, not kept).
fn read_message(input: &mut impl BufRead) -> Result<Option<Vec<u8>>, ()> {
    let mut line = Vec::new();
    match input
        .by_ref()
        .take(LINE_MAX as u64 + 1)
        .read_until(b'\n', &mut line)
    {
        Ok(0) | Err(_) => Ok(None),
        Ok(_) if line.len() > LINE_MAX => {
            if !line.ends_with(b"\n") && !skip_line(input) {
                return Ok(None);
            }
            Err(())
        }
        Ok(_) => Ok(Some(line)),
    }
}

fn main() {
    // The current folder is the agent's, not ours.
    unsafe {
        libc::chdir(c"/".as_ptr());
        libc::signal(libc::SIGPIPE, libc::SIG_IGN);
    }
    let stdin = std::io::stdin();
    let mut input = BufReader::new(stdin.lock());
    let mut out = std::io::stdout().lock();
    let mut session = Session::default();
    loop {
        let reply = match read_message(&mut input) {
            Ok(None) => return,
            Err(()) => Some(error(&Value::Null, -32700, "Parse error")),
            Ok(Some(line)) if line.iter().all(u8::is_ascii_whitespace) => None,
            Ok(Some(line)) => match serde_json::from_slice::<Value>(&line) {
                Ok(message) => session.line(&message),
                Err(_) => Some(error(&Value::Null, -32700, "Parse error")),
            },
        };
        if let Some(reply) = reply {
            let mut bytes = reply.to_string().into_bytes();
            bytes.push(b'\n');
            if out.write_all(&bytes).and_then(|()| out.flush()).is_err() {
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn initialize_negotiates_a_version_it_speaks_and_names_the_product() {
        let mut s = Session::default();
        let asked = json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "x", "version": "1"}}});
        let r = s.line(&asked).unwrap();
        assert_eq!(r["result"]["protocolVersion"], "2025-06-18");
        assert_eq!(r["result"]["serverInfo"]["name"], "shelltown");
        assert_eq!(
            r["result"]["serverInfo"]["version"],
            include_str!("../../../VERSION").trim()
        );
        // The flow the person expects: the list first, then each choice applied at once, Undo in Shelltown's notice.
        let said = r["result"]["instructions"].as_str().unwrap();
        for part in ["list_settings", "change_setting", "Never ask", "Undo"] {
            assert!(said.contains(part), "{part}: {said}");
        }
        let future = json!({"jsonrpc": "2.0", "id": 2, "method": "initialize", "params": {"protocolVersion": "2099-01-01"}});
        assert_eq!(
            s.line(&future).unwrap()["result"]["protocolVersion"],
            VERSIONS[0]
        );
    }

    #[test]
    fn notifications_get_no_answer_and_bad_requests_an_error() {
        let mut s = Session::default();
        assert!(s
            .line(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}))
            .is_none());
        let r = s
            .line(&json!({"jsonrpc": "2.0", "id": "a", "method": "resources/list"}))
            .unwrap();
        assert_eq!(r["error"]["code"], -32601);
        assert_eq!(r["id"], "a");
        // A request whose method is not a text keeps its id in the error.
        let r = s
            .line(&json!({"jsonrpc": "2.0", "id": 7, "method": 12}))
            .unwrap();
        assert_eq!(
            (r["error"]["code"].clone(), r["id"].clone()),
            (json!(-32600), json!(7))
        );
        // A response sent to this server is not answered.
        assert!(s
            .line(&json!({"jsonrpc": "2.0", "id": 8, "result": {}}))
            .is_none());
    }

    #[test]
    fn a_batch_is_answered_only_where_the_version_allows_it() {
        let ping = |id: u64| json!({"jsonrpc": "2.0", "id": id, "method": "ping"});
        let mut newest = Session::default();
        newest.line(&json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-06-18"}}));
        let r = newest.line(&json!([ping(2), ping(3)])).unwrap();
        assert_eq!(r["error"]["code"], -32600, "{r}");
        let mut older = Session::default();
        older.line(&json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-03-26"}}));
        let r = older
            .line(&json!([ping(2), {"jsonrpc": "2.0", "method": "notifications/initialized"}, ping(3)]))
            .unwrap();
        assert_eq!(r.as_array().map(Vec::len), Some(2), "{r}");
        assert_eq!(older.line(&json!([])).unwrap()["error"]["code"], -32600);
    }

    #[test]
    fn the_tools_are_the_four_the_engine_knows() {
        let names: Vec<String> = tools()
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["name"].as_str().unwrap().to_string())
            .collect();
        assert_eq!(
            names,
            [
                "list_settings",
                "change_setting",
                "office_status",
                "suggest_tour"
            ]
        );
        let mut s = Session::default();
        let r = s
            .line(&json!({"jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": {"name": "run_command", "arguments": {}}}))
            .unwrap();
        assert_eq!(r["error"]["code"], -32602);
    }

    #[test]
    fn a_call_frame_carries_only_scalars_the_tool_takes() {
        let f = call_frame(
            4,
            "change_setting",
            &json!({"key": "ui.ambiance", "value": "nuit", "extra": 1}),
        )
        .unwrap();
        assert_eq!(
            f,
            json!({"type": "mcp.call", "v": 1, "id": 4, "tool": "change_setting", "key": "ui.ambiance", "value": "nuit", "what": null})
        );
        let f = call_frame(5, "list_settings", &json!({"key": "x", "value": 1})).unwrap();
        assert_eq!(f["key"], Value::Null);
        assert_eq!(f["value"], Value::Null);
        // A key too long is not passed on: the engine then says the setting is unknown.
        let f = call_frame(
            6,
            "change_setting",
            &json!({"key": "k".repeat(65), "value": 1}),
        )
        .unwrap();
        assert_eq!(f["key"], Value::Null);
        assert!(call_frame(
            7,
            "change_setting",
            &json!({"key": "a", "value": "v".repeat(2000)})
        )
        .is_err());
        // Never a list or an object, however shallow or deep.
        for value in [json!([1]), json!({"a": {"b": [[[]]]}})] {
            assert!(matches!(
                call_frame(
                    8,
                    "change_setting",
                    &json!({"key": "ui.ambiance", "value": value})
                ),
                Err(Refused::Said(_))
            ));
        }
    }

    #[test]
    fn an_overlong_line_is_read_past_without_being_kept() {
        let mut text = vec![b'x'; LINE_MAX + 10];
        text.extend_from_slice(b"\n{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"ping\"}\n");
        let mut input = BufReader::with_capacity(4096, &text[..]);
        assert_eq!(read_message(&mut input), Err(()));
        let next = read_message(&mut input).unwrap().unwrap();
        assert!(next.starts_with(b"{\"jsonrpc\""));
        assert_eq!(read_message(&mut input), Ok(None));
    }
}
