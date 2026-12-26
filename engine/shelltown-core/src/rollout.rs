//! What Shelltown can read, safely, of a Codex thread's rollout when it has no messages of its own (issue #42, decision 0028): the
//! last requests of the person, the last replies of the agent, the files the agent patched, the commands it ran and how they ended.
//!
//! Pure: bytes in, a bounded digest out. The caller reads the tail of the file with a bounded, link-refusing read. Codex's format is
//! internal and undocumented; two shapes are understood (the `item_completed` events of 0.167 and the older
//! `user_message` / `agent_message` events), anything else is ignored. **Everything in the digest is hostile text**: the caller
//! neutralises it, masks secrets and fences it before it goes anywhere.
use serde_json::Value;

/// Longest line read (bytes); a longer one is skipped, never fatal.
const MAX_LINE: usize = 1024 * 1024;
/// Requests and replies kept (the most recent).
const KEEP_TEXTS: usize = 8;
/// Longest text kept for one message (characters): the caller bounds it again.
const MAX_TEXT: usize = 12_000;
/// Files kept, commands kept.
const MAX_FILES: usize = 200;
const MAX_COMMANDS: usize = 60;

/// How the agent touched a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Touch {
    Created,
    Modified,
    Deleted,
}

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Digest {
    /// What the person asked, oldest first (the last `KEEP_TEXTS`).
    pub requests: Vec<String>,
    /// What the agent answered (final answers, not its running commentary), oldest first.
    pub replies: Vec<String>,
    /// Files patched, in order of first touch, with the nature of the last touch.
    pub files: Vec<(String, Touch)>,
    /// Commands run, most recent last: the command and its exit code.
    pub commands: Vec<(String, Option<i64>)>,
    /// The bytes did not start at the beginning of the file: older events are not in the digest.
    pub partial: bool,
}

fn text_of_content(content: &Value) -> String {
    match content {
        Value::String(s) => s.clone(),
        Value::Array(parts) => parts
            .iter()
            .filter_map(|p| p.get("text").and_then(Value::as_str))
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    }
}

fn clip(s: &str) -> String {
    s.chars().take(MAX_TEXT).collect()
}

fn push_text(list: &mut Vec<String>, text: String) {
    let text = clip(text.trim());
    if text.is_empty() || list.last() == Some(&text) {
        return;
    }
    list.push(text);
    if list.len() > KEEP_TEXTS {
        list.remove(0);
    }
}

/// `["zsh", "-lc", "npm test"]` is the command `npm test`: the shell wrapper Codex adds is not part of what was run.
fn command_text(v: &Value) -> String {
    let words: Vec<&str> = match v {
        Value::Array(a) => a.iter().filter_map(Value::as_str).collect(),
        Value::String(s) => return s.clone(),
        _ => return String::new(),
    };
    match words.as_slice() {
        [shell, flag, script]
            if matches!(*flag, "-lc" | "-c" | "-ic")
                && matches!(
                    shell.rsplit('/').next(),
                    Some("zsh" | "bash" | "sh" | "fish")
                ) =>
        {
            (*script).to_string()
        }
        _ => words.join(" "),
    }
}

/// The files an `apply_patch` input names: `*** Add File: p`, `*** Update File: p`, `*** Delete File: p`.
fn patched_files(patch: &str) -> Vec<(String, Touch)> {
    patch
        .lines()
        .filter_map(|l| {
            let l = l.trim_end();
            let (rest, touch) = [
                ("*** Add File: ", Touch::Created),
                ("*** Update File: ", Touch::Modified),
                ("*** Delete File: ", Touch::Deleted),
            ]
            .into_iter()
            .find_map(|(prefix, touch)| l.strip_prefix(prefix).map(|r| (r, touch)))?;
            let path = rest.trim();
            (!path.is_empty() && path.len() <= 1024).then(|| (path.to_string(), touch))
        })
        .collect()
}

fn note_file(files: &mut Vec<(String, Touch)>, path: String, touch: Touch) {
    if let Some(slot) = files.iter_mut().find(|(p, _)| *p == path) {
        slot.1 = match (slot.1, touch) {
            // Created then edited is still a creation; created then deleted leaves nothing worth listing as a creation.
            (Touch::Created, Touch::Modified) => Touch::Created,
            (_, t) => t,
        };
    } else if files.len() < MAX_FILES {
        files.push((path, touch));
    }
}

/// Reads the lines of a rollout (or of its tail). `from_start` says whether `bytes` begin at the first line of the file; if not, the
/// first (probably cut) line is dropped and the digest is marked partial.
pub fn digest(bytes: &[u8], from_start: bool) -> Digest {
    let mut d = Digest {
        partial: !from_start,
        ..Digest::default()
    };
    let mut lines = bytes.split(|b| *b == b'\n');
    if !from_start {
        lines.next();
    }
    for raw in lines {
        if raw.is_empty() || raw.len() > MAX_LINE {
            continue;
        }
        let Ok(v) = serde_json::from_slice::<Value>(raw) else {
            continue;
        };
        let p = &v["payload"];
        match (v["type"].as_str(), p["type"].as_str()) {
            (Some("event_msg"), Some("item_completed")) => {
                let item = &p["item"];
                match item["type"].as_str() {
                    Some("UserMessage") => {
                        push_text(&mut d.requests, text_of_content(&item["content"]));
                    }
                    // The agent narrates while it works ("commentary"); only its answers are replies.
                    Some("AgentMessage") if item["phase"].as_str() != Some("commentary") => {
                        push_text(&mut d.replies, text_of_content(&item["content"]));
                    }
                    Some("CommandExecution") => {
                        let command = command_text(&item["command"]);
                        if !command.is_empty() {
                            d.commands.push((command, item["exit_code"].as_i64()));
                            if d.commands.len() > MAX_COMMANDS {
                                d.commands.remove(0);
                            }
                        }
                    }
                    _ => {}
                }
            }
            (Some("event_msg"), Some("user_message")) => {
                push_text(&mut d.requests, p["message"].as_str().unwrap_or("").into());
            }
            (Some("event_msg"), Some("agent_message")) => {
                push_text(&mut d.replies, p["message"].as_str().unwrap_or("").into());
            }
            (Some("event_msg"), Some("task_complete")) => {
                if let Some(m) = p["last_agent_message"].as_str() {
                    push_text(&mut d.replies, m.into());
                }
            }
            (Some("response_item"), Some("custom_tool_call")) if p["name"] == "apply_patch" => {
                if let Some(input) = p["input"].as_str() {
                    for (path, touch) in patched_files(input) {
                        note_file(&mut d.files, path, touch);
                    }
                }
            }
            _ => {}
        }
    }
    d
}

#[cfg(test)]
mod tests {
    use super::*;

    fn jl(values: &[Value]) -> Vec<u8> {
        values
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join("\n")
            .into_bytes()
    }

    fn item(kind: &str, extra: Value) -> Value {
        let mut item = serde_json::json!({"type": kind});
        for (k, v) in extra.as_object().unwrap() {
            item[k] = v.clone();
        }
        serde_json::json!({"type": "event_msg", "payload": {"type": "item_completed", "item": item}})
    }

    #[test]
    fn reads_the_requests_replies_commands_and_patched_files_of_codex_0_167() {
        let bytes = jl(&[
            item(
                "UserMessage",
                serde_json::json!({"content": [{"type": "text", "text": "Review the cache"}]}),
            ),
            item(
                "AgentMessage",
                serde_json::json!({"phase": "commentary", "content": [{"type": "text", "text": "Looking"}]}),
            ),
            serde_json::json!({"type": "response_item", "payload": {"type": "custom_tool_call", "name": "apply_patch",
                "input": "*** Begin Patch\n*** Add File: src/a.ts\n+x\n*** Update File: src/a.ts\n@@\n*** Delete File: old.ts\n*** End Patch"}}),
            item(
                "CommandExecution",
                serde_json::json!({"command": ["zsh", "-lc", "npm test"], "exit_code": 1}),
            ),
            item(
                "AgentMessage",
                serde_json::json!({"phase": "final_answer", "content": [{"type": "text", "text": "- one\n- two"}]}),
            ),
            serde_json::json!({"type": "event_msg", "payload": {"type": "task_complete", "last_agent_message": "- one\n- two"}}),
        ]);
        let d = digest(&bytes, true);
        assert_eq!(d.requests, vec!["Review the cache"]);
        assert_eq!(
            d.replies,
            vec!["- one\n- two"],
            "commentary is not a reply, a repeat is not a second one"
        );
        assert_eq!(d.commands, vec![("npm test".to_string(), Some(1))]);
        assert_eq!(
            d.files,
            vec![
                ("src/a.ts".to_string(), Touch::Created),
                ("old.ts".to_string(), Touch::Deleted)
            ]
        );
        assert!(!d.partial);
    }

    #[test]
    fn reads_the_older_event_shape_and_drops_the_cut_first_line_of_a_tail() {
        let mut bytes = b"cut-in-the-middle\":1}\n".to_vec();
        bytes.extend(jl(&[
            serde_json::json!({"type": "event_msg", "payload": {"type": "user_message", "message": "hello"}}),
            serde_json::json!({"type": "event_msg", "payload": {"type": "agent_message", "message": "Done."}}),
        ]));
        let d = digest(&bytes, false);
        assert_eq!(d.requests, vec!["hello"]);
        assert_eq!(d.replies, vec!["Done."]);
        assert!(d.partial);
    }

    #[test]
    fn garbage_hostile_and_oversized_lines_are_ignored_and_everything_is_bounded() {
        let mut bytes = vec![0xff, 0xfe, b'\n'];
        bytes.extend(b"{not json}\n");
        let mut lines = Vec::new();
        for n in 0..40 {
            lines.push(serde_json::json!({"type": "event_msg", "payload": {"type": "user_message", "message": format!("request {n}")}}));
        }
        lines.push(serde_json::json!({"type": "event_msg", "payload": {"type": "agent_message", "message": "x".repeat(50_000)}}));
        bytes.extend(jl(&lines));
        let d = digest(&bytes, true);
        assert_eq!(d.requests.len(), KEEP_TEXTS);
        assert_eq!(d.requests.last().unwrap(), "request 39");
        assert_eq!(d.replies[0].chars().count(), MAX_TEXT);
        let none = digest(b"", true);
        assert!(none.requests.is_empty() && none.files.is_empty());
    }
}
