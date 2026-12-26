//! `shelltown-hook statusline`: the status line command of a Claude Code that Shelltown hosts (set by the `--settings` file of its
//! launch). Claude Code gives it a JSON object on standard input after each message; this mode
//!
//! 1. extracts numbers and short identifiers only (the session, the model, the context window, the cost, the subscription
//!    windows) and sends them in one `hook.statusline` frame to the engine, with the same peer checks as the other frames and
//!    short timeouts, silently on any failure: it must never slow or break the CLI's status line;
//! 2. then prints the person's own status line: when their user settings (`~/.claude/settings.json`, read-only, bounded) have a
//!    `statusLine` of type `command`, it runs that command as Claude Code would (`/bin/sh -c`, the same standard input, the same
//!    environment, the folder Claude Code started it in) and passes its output and exit code through. Otherwise it prints nothing.
use serde_json::{json, Map, Value};
use std::time::Duration;

/// Settings larger than this are not read: no status line of the person's then.
const SETTINGS_MAX: u64 = 1 << 20;
/// The subscription windows kept (`five_hour`, `seven_day`, the per-model weeks…).
const WINDOWS_MAX: usize = 8;
/// A reset further than this from now is wrong: dropped.
const RESET_MAX_MS: u64 = 400 * 24 * 60 * 60 * 1000;
/// Sending the frame never takes longer than this.
pub const SEND_TIMEOUT: Duration = Duration::from_millis(300);

fn harmless_id(id: &str) -> bool {
    (1..=40).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

fn uuid_like(s: &str) -> bool {
    s.len() == 36
        && s.bytes().enumerate().all(|(i, b)| {
            if matches!(i, 8 | 13 | 18 | 23) {
                b == b'-'
            } else {
                b.is_ascii_hexdigit()
            }
        })
}

fn model_id(s: &str) -> bool {
    (1..=120).contains(&s.len())
        && s.bytes().all(|b| {
            b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b':' | b'[' | b']' | b'-')
        })
}

/// A short label to display: printable, no control or format character, 60 characters at most.
fn display_name(s: &str) -> Option<String> {
    let ok = s.chars().count() <= 60
        && s.chars().all(|c| {
            !c.is_control() && !matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{feff}')
        });
    (ok && !s.trim().is_empty()).then(|| s.to_string())
}

fn number(v: Option<&Value>, max: f64) -> Option<f64> {
    v?.as_f64()
        .filter(|x| x.is_finite() && *x >= 0.0 && *x <= max)
}

/// `resets_at`: Unix seconds (milliseconds if the value is already that large), capped at 400 days from now (as the engine does).
fn reset_ms(v: Option<&Value>, now: u64) -> Option<u64> {
    let x = v?.as_f64().filter(|x| x.is_finite() && *x > 0.0)?;
    let ms = if x > 1e11 { x } else { x * 1000.0 } as u64;
    Some(ms.min(now.saturating_add(RESET_MAX_MS)))
}

/// The frame for the engine, from what Claude Code gave. None when the input names no session.
pub fn frame(input: &Value, now: u64) -> Option<Value> {
    let session = input.get("session_id")?.as_str().filter(|s| uuid_like(s))?;
    let model = input.get("model").and_then(|m| {
        let id = m.get("id")?.as_str().filter(|s| model_id(s))?;
        let label = m
            .get("display_name")
            .and_then(Value::as_str)
            .and_then(display_name);
        Some(json!({"id": id, "displayName": label}))
    });
    let context = input.get("context_window").and_then(|c| {
        let used = number(c.get("used_percentage"), 100.0)?;
        let size = c
            .get("context_window_size")
            .and_then(Value::as_u64)
            .filter(|n| (1..=100_000_000).contains(n));
        Some(json!({"usedPercentage": used, "windowSize": size}))
    });
    let cost = number(input.get("cost").and_then(|c| c.get("total_cost_usd")), 1e6);
    let mut windows = Vec::new();
    if let Some(limits) = input.get("rate_limits").and_then(Value::as_object) {
        let mut names: Vec<&String> = limits.keys().filter(|k| harmless_id(k)).collect();
        // The session and weekly windows first: more names than are kept never push them out.
        names.sort_by_key(|n| {
            (
                !(n.as_str() == "five_hour" || n.starts_with("seven_day")),
                n.as_str(),
            )
        });
        for name in names.into_iter().take(WINDOWS_MAX) {
            let w = &limits[name];
            if !w.is_object() {
                continue;
            }
            windows.push(json!({
                "id": name,
                "usedPercentage": number(w.get("used_percentage"), 1000.0),
                "resetsAt": reset_ms(w.get("resets_at"), now),
            }));
        }
    }
    Some(json!({
        "type": "hook.statusline", "v": 1, "sentAt": now, "sessionId": session,
        "model": model, "context": context, "costUsd": cost, "rateLimits": windows,
    }))
}

/// The person's own status line command, from their user settings: `statusLine.type == "command"`. Shelltown's own is never run
/// again from here.
pub fn own_command(settings: &Value) -> Option<String> {
    let line = settings.get("statusLine")?.as_object()?;
    if line.get("type").and_then(Value::as_str) != Some("command") {
        return None;
    }
    let command = line.get("command")?.as_str()?.trim();
    if command.is_empty()
        || command.contains('\0')
        || (command.contains("shelltown-hook") && command.contains("statusline"))
    {
        return None;
    }
    Some(command.to_string())
}

/// The person's user settings, where Claude Code reads them: `$CLAUDE_CONFIG_DIR/settings.json` when that names an absolute
/// folder, otherwise `~/.claude/settings.json`. Read-only, bounded.
pub fn read_settings(home: &str) -> Option<Value> {
    use std::io::Read;
    let dir = std::env::var("CLAUDE_CONFIG_DIR")
        .ok()
        .filter(|d| d.starts_with('/') && !d.contains('\0'))
        .unwrap_or_else(|| format!("{home}/.claude"));
    let file = std::fs::File::open(format!("{dir}/settings.json")).ok()?;
    let mut text = Vec::new();
    file.take(SETTINGS_MAX + 1).read_to_end(&mut text).ok()?;
    if text.len() as u64 > SETTINGS_MAX {
        return None;
    }
    serde_json::from_slice::<Map<String, Value>>(&text)
        .ok()
        .map(Value::Object)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What claude 2.1.292 gave for real (haiku, a subscription), every personal value replaced.
    const REAL: &str = include_str!("../../fixtures/statusline/claude-2.1.292.json");
    const NOW: u64 = 1_794_361_000_000;

    #[test]
    fn the_real_payload_gives_numbers_and_short_identifiers_only() {
        let f = frame(&serde_json::from_str(REAL).unwrap(), NOW).unwrap();
        assert_eq!(f["type"], "hook.statusline");
        assert_eq!(f["sessionId"], "5c4f50fb-aca6-464f-a394-68ab697dcf51");
        assert_eq!(
            f["model"],
            json!({"id": "claude-haiku-4-5-20251001", "displayName": "Haiku 4.5"})
        );
        assert_eq!(
            f["context"],
            json!({"usedPercentage": 18.0, "windowSize": 200000})
        );
        assert_eq!(f["costUsd"], 0.07389);
        assert_eq!(
            f["rateLimits"],
            json!([{"id": "seven_day", "usedPercentage": 58.0, "resetsAt": 1_794_654_000_000u64}])
        );
        // Nothing else of the payload goes out: no path, no name, no prompt identifier.
        let text = f.to_string();
        for absent in [
            "/Users/",
            "cwd",
            "transcript",
            "example-session-name",
            "0606b045",
            "prompt_cache",
        ] {
            assert!(!text.contains(absent), "{absent} in {text}");
        }
        assert_eq!(f.as_object().unwrap().len(), 8, "{text}");
    }

    #[test]
    fn hostile_values_are_dropped_not_passed_on() {
        let long = "a".repeat(41);
        let mut limits = serde_json::Map::new();
        limits.insert("Five Hour".into(), json!({"used_percentage": 1}));
        limits.insert(
            "five_hour".into(),
            json!({"used_percentage": 1e9, "resets_at": 9e15}),
        );
        limits.insert("seven_day".into(), json!("full"));
        limits.insert(long, json!({"used_percentage": 1}));
        let v = json!({
            "session_id": "5c4f50fb-aca6-464f-a394-68ab697dcf51",
            "model": {"id": "claude\u{1b}[31m", "display_name": "x"},
            "context_window": {"used_percentage": 140, "context_window_size": -3},
            "cost": {"total_cost_usd": "free"},
            "rate_limits": limits,
        });
        let f = frame(&v, NOW).unwrap();
        assert!(
            f["model"].is_null() && f["context"].is_null() && f["costUsd"].is_null(),
            "{f}"
        );
        assert_eq!(
            f["rateLimits"],
            json!([{"id": "five_hour", "usedPercentage": null, "resetsAt": NOW + RESET_MAX_MS}])
        );
        let label = json!({"session_id": "5c4f50fb-aca6-464f-a394-68ab697dcf51",
            "model": {"id": "opus", "display_name": "Op\u{202e}us"}});
        assert_eq!(
            frame(&label, NOW).unwrap()["model"],
            json!({"id": "opus", "displayName": null})
        );
        for bad in [
            json!({}),
            json!({"session_id": "../../etc"}),
            json!({"session_id": 7}),
            json!([1]),
        ] {
            assert!(frame(&bad, NOW).is_none(), "{bad}");
        }
    }

    #[test]
    fn many_windows_never_push_out_the_session_and_weekly_ones() {
        let mut limits = serde_json::Map::new();
        for n in 0..12 {
            limits.insert(format!("a{n:02}"), json!({"used_percentage": 1}));
        }
        limits.insert("seven_day".into(), json!({"used_percentage": 2}));
        limits.insert("five_hour".into(), json!({"used_percentage": 3}));
        let v =
            json!({"session_id": "5c4f50fb-aca6-464f-a394-68ab697dcf51", "rate_limits": limits});
        let f = frame(&v, NOW).unwrap();
        let ids: Vec<&str> = f["rateLimits"]
            .as_array()
            .unwrap()
            .iter()
            .map(|w| w["id"].as_str().unwrap())
            .collect();
        assert_eq!(ids.len(), WINDOWS_MAX);
        assert_eq!(&ids[..2], ["five_hour", "seven_day"]);
    }

    #[test]
    fn only_a_command_status_line_of_the_person_is_run() {
        let own = |v: Value| own_command(&v);
        assert_eq!(
            own(json!({"statusLine": {"type": "command", "command": " ~/bin/line.sh "}}))
                .as_deref(),
            Some("~/bin/line.sh")
        );
        assert!(own(json!({"statusLine": {"type": "static", "command": "x"}})).is_none());
        assert!(own(json!({"statusLine": {"type": "command", "command": "  "}})).is_none());
        assert!(own(json!({"statusLine": "echo x"})).is_none());
        assert!(own(json!({})).is_none());
        // Never Shelltown's own again (a loop).
        assert!(own(
            json!({"statusLine": {"type": "command", "command": "'/A/shelltown-hook' statusline"}})
        )
        .is_none());
    }
}
