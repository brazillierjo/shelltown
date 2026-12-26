//! Installation of the hook in `~/.claude/settings.json` (brief, section 11; PROTOCOL.md, `hook_install` gesture).
//!
//! Nothing is written without explicit agreement given on the native surface (`install_via_gesture`). The exact change is
//! computed first (`plan_*`), shown in full, backed up, then applied by a merge that touches no other hook.
//! Uninstalling removes only the entries of this binary. `status` compares the file with what was installed and
//! returns `Tampered` if the entry changed: the interface then shows "protection inactive".
//!
//! This module never reads `HOME`: the home folder is an argument, given by `getpwuid` on the caller's side, or by a
//! temporary folder in tests.
use crate::decisions::{helper_text as gt, Decisions, GestureOutcome};
use serde_json::{json, Map, Value};
use shelltown_core::fingerprint::sha256_hex;
use shelltown_core::protocol::{DisplayField, DisplayFieldType, GestureKind};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Events whose state the hook observes without ever answering. `PermissionRequest` has its own entry.
pub const OBSERVED: &[&str] = &[
    "SessionStart",
    "UserPromptSubmit",
    "PreToolUse",
    "PostToolUse",
    "PostToolUseFailure",
    "Notification",
    "Stop",
    "SubagentStart",
    "SubagentStop",
    "SessionEnd",
];
const PERMISSION_TIMEOUT: u64 = 125;
const OBSERVE_TIMEOUT: u64 = 5;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Protection {
    Active,
    NotInstalled,
    /// The entry changed since installation, or hooks are turned off: "protection inactive".
    Tampered(String),
    Unreadable(String),
}

#[derive(Debug, Clone)]
pub struct Plan {
    pub settings_path: PathBuf,
    pub backup_path: Option<PathBuf>,
    pub before: Option<String>,
    pub after: String,
    /// The exact change, field by field, for the native surface.
    pub changes: Vec<DisplayField>,
    pub install: bool,
    pub noop: bool,
}

fn is_ours(entry: &Value, hook_path: &str) -> bool {
    entry
        .get("command")
        .and_then(Value::as_str)
        .is_some_and(|c| {
            c == hook_path || (c.ends_with("/shelltown-hook") && c.contains("Shelltown"))
        })
}

fn our_entry(hook_path: &str, mode: &str) -> Value {
    json!({"type": "command", "command": hook_path, "args": [mode], "timeout": if mode == "permission" { PERMISSION_TIMEOUT } else { OBSERVE_TIMEOUT }})
}

/// The expected entries, per event. Used for installation and for the comparison in `status`.
pub fn expected_entries(hook_path: &str) -> Vec<(String, Value)> {
    let mut out = vec![(
        "PermissionRequest".to_string(),
        our_entry(hook_path, "permission"),
    )];
    out.extend(
        OBSERVED
            .iter()
            .map(|e| ((*e).to_string(), our_entry(hook_path, "observe"))),
    );
    out
}

pub fn settings_path(home: &Path) -> PathBuf {
    home.join(".claude").join("settings.json")
}

fn read_settings(path: &Path) -> Result<(Option<String>, Map<String, Value>), String> {
    match std::fs::read_to_string(path) {
        Ok(text) => {
            let value: Value = serde_json::from_str(&text)
                .map_err(|_| "settings unreadable: nothing is modified".to_string())?;
            match value {
                Value::Object(map) => Ok((Some(text), map)),
                _ => Err("settings are not an object: nothing is modified".into()),
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok((None, Map::new())),
        Err(_) => Err("settings inaccessible".into()),
    }
}

fn field(path: &str, value: &str) -> DisplayField {
    DisplayField {
        path: path.to_string(),
        type_: DisplayFieldType::String,
        value: crate::strict::visible(value).0,
        flagged: None,
    }
}

/// Computes the installation without writing anything.
pub fn plan_install(home: &Path, hook_path: &str) -> Result<Plan, String> {
    let path = settings_path(home);
    let (before, mut map) = read_settings(&path)?;
    let mut hooks = match map.remove("hooks") {
        None => Map::new(),
        Some(Value::Object(h)) => h,
        Some(_) => return Err("`hooks` is not an object: nothing is modified".into()),
    };
    let mut changes = Vec::new();
    for (event, entry) in expected_entries(hook_path) {
        let list = match hooks.remove(&event) {
            None => Vec::new(),
            Some(Value::Array(a)) => a,
            Some(_) => {
                return Err(format!(
                    "`hooks.{event}` is not a list: nothing is modified"
                ))
            }
        };
        let mut list = list;
        let present = list.iter().any(|group| {
            group
                .get("hooks")
                .and_then(Value::as_array)
                .is_some_and(|hs| {
                    hs.iter()
                        .any(|h| is_ours(h, hook_path) && h.get("args") == entry.get("args"))
                })
        });
        if !present {
            list.push(json!({"hooks": [entry.clone()]}));
            changes.push(field(
                &format!("hooks.{event}[{}]", list.len() - 1),
                &serde_json::to_string(&entry).unwrap_or_default(),
            ));
        }
        hooks.insert(event, Value::Array(list));
    }
    let noop = changes.is_empty();
    map.insert("hooks".into(), Value::Object(hooks));
    let after =
        serde_json::to_string_pretty(&Value::Object(map)).map_err(|_| "serialization")? + "\n";
    if !noop {
        changes.insert(
            0,
            field(&gt("gx.hook.path_file", &[]), &path.to_string_lossy()),
        );
        changes.push(field(
            &gt("gx.hook.path_backup", &[]),
            &gt("gx.hook.backup", &[]),
        ));
        changes.push(field(
            &gt("gx.hook.path_note", &[]),
            &gt("gx.hook.note", &[]),
        ));
    }
    let backup_path = before.as_ref().map(|_| backup_name(&path));
    Ok(Plan {
        settings_path: path,
        backup_path,
        before,
        after,
        changes,
        install: true,
        noop,
    })
}

/// Computes the uninstallation: only the entries of this binary go.
pub fn plan_uninstall(home: &Path, hook_path: &str) -> Result<Plan, String> {
    let path = settings_path(home);
    let (before, mut map) = read_settings(&path)?;
    let mut changes = Vec::new();
    if let Some(Value::Object(mut hooks)) = map.remove("hooks") {
        let events: Vec<String> = hooks.keys().cloned().collect();
        for event in events {
            let Some(Value::Array(groups)) = hooks.remove(&event) else {
                if let Some(v) = hooks.get(&event) {
                    let _ = v;
                }
                continue;
            };
            let mut kept_groups = Vec::new();
            for mut group in groups {
                if let Some(list) = group.get_mut("hooks").and_then(Value::as_array_mut) {
                    let before_len = list.len();
                    list.retain(|h| !is_ours(h, hook_path));
                    if list.len() != before_len {
                        changes.push(field(
                            &format!("hooks.{event}"),
                            &gt("gx.hook.remove_entry", &[]),
                        ));
                    }
                    if list.is_empty() {
                        continue;
                    }
                }
                kept_groups.push(group);
            }
            if !kept_groups.is_empty() {
                hooks.insert(event, Value::Array(kept_groups));
            }
        }
        if !hooks.is_empty() {
            map.insert("hooks".into(), Value::Object(hooks));
        }
    } else if map.contains_key("hooks") {
        return Err("`hooks` is not an object: nothing is modified".into());
    }
    let noop = changes.is_empty();
    let after =
        serde_json::to_string_pretty(&Value::Object(map)).map_err(|_| "serialization")? + "\n";
    if !noop {
        changes.insert(0, field("fichier", &path.to_string_lossy()));
    }
    let backup_path = before.as_ref().map(|_| backup_name(&path));
    Ok(Plan {
        settings_path: path,
        backup_path,
        before,
        after,
        changes,
        install: false,
        noop,
    })
}

fn backup_name(path: &Path) -> PathBuf {
    let ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis());
    path.with_file_name(format!("settings.json.shelltown-backup-{ms}"))
}

/// Writes the plan: backup, then atomic replacement. A symbolic-link file is followed to its target.
pub fn apply(plan: &Plan, marker: Option<&Path>, hook_path: &str) -> Result<(), String> {
    if plan.noop {
        return Ok(());
    }
    let target =
        std::fs::canonicalize(&plan.settings_path).unwrap_or_else(|_| plan.settings_path.clone());
    let dir = target.parent().ok_or("settings folder")?;
    std::fs::create_dir_all(dir).map_err(|_| "settings folder inaccessible")?;
    if let (Some(before), Some(backup)) = (&plan.before, &plan.backup_path) {
        use std::io::Write;
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(backup)
            .map_err(|_| "backup impossible: nothing is modified")?;
        f.write_all(before.as_bytes())
            .map_err(|_| "backup impossible: nothing is modified")?;
    }
    let mode = std::fs::metadata(&target).map_or(0o600, |m| m.permissions().mode() & 0o777);
    let tmp = dir.join(format!(
        ".settings.json.shelltown-tmp-{}",
        std::process::id()
    ));
    {
        use std::io::Write;
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(mode)
            .open(&tmp)
            .map_err(|_| "write impossible")?;
        f.write_all(plan.after.as_bytes())
            .map_err(|_| "write impossible")?;
        f.sync_all().ok();
    }
    std::fs::rename(&tmp, &target).map_err(|_| {
        let _ = std::fs::remove_file(&tmp);
        "remplacement impossible"
    })?;
    if let Some(marker) = marker {
        if plan.install {
            let after = serde_json::from_str::<Value>(&plan.after).ok();
            write_marker(
                marker,
                hook_path,
                after
                    .as_ref()
                    .and_then(Value::as_object)
                    .unwrap_or(&Map::new()),
            );
        } else {
            let _ = std::fs::remove_file(marker);
        }
    }
    Ok(())
}

/// What others put in the settings that can get something approved without going through Shelltown (final audit, attack 13):
/// the `PermissionRequest` and `PreToolUse` hooks that are not exactly ours (the first `allow` wins, and a name
/// that looks like ours does not count), the `permissions` rules and the modes that skip the prompt. Stable fingerprint:
/// any entry added, removed or modified changes it.
fn foreign_digest(map: &Map<String, Value>, hook_path: &str) -> String {
    let mut parts: Vec<Value> = Vec::new();
    for event in ["PermissionRequest", "PreToolUse"] {
        let groups = map
            .get("hooks")
            .and_then(|h| h.get(event))
            .and_then(Value::as_array);
        for group in groups.into_iter().flatten() {
            let mut group = group.clone();
            if let Some(list) = group.get_mut("hooks").and_then(Value::as_array_mut) {
                list.retain(|h| h.get("command").and_then(Value::as_str) != Some(hook_path));
                if list.is_empty() {
                    continue;
                }
            }
            parts.push(json!([event, group]));
        }
    }
    for key in [
        "permissions",
        "skipDangerousModePermissionPrompt",
        "defaultMode",
        "enableAllProjectMcpServers",
        "allowedTools",
    ] {
        if let Some(v) = map.get(key) {
            parts.push(json!([key, v]));
        }
    }
    sha256_hex(serde_json::to_string(&parts).unwrap_or_default().as_bytes())
}

fn write_marker(marker: &Path, hook_path: &str, map: &Map<String, Value>) {
    if let Some(parent) = marker.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let text = json!({"v": 2, "expected": expected_digest(hook_path), "hook": hook_path, "foreign": foreign_digest(map, hook_path)}).to_string();
    let _ = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(marker)
        .and_then(|mut f| {
            use std::io::Write;
            f.write_all(text.as_bytes())
        });
}

/// The reference state recorded at installation is no longer that of the current settings.
fn foreign_changed(map: &Map<String, Value>, hook_path: &str, marker: Option<&Path>) -> bool {
    let Some(text) = marker.and_then(|m| std::fs::read_to_string(m).ok()) else {
        return false;
    };
    let Some(recorded) = serde_json::from_str::<Value>(&text)
        .ok()
        .and_then(|v| v.get("foreign").and_then(Value::as_str).map(str::to_string))
    else {
        return false;
    };
    recorded != foreign_digest(map, hook_path)
}

fn expected_digest(hook_path: &str) -> String {
    let all: Vec<Value> = expected_entries(hook_path)
        .into_iter()
        .map(|(e, v)| json!([e, v]))
        .collect();
    sha256_hex(serde_json::to_string(&all).unwrap_or_default().as_bytes())
}

/// Protection state. `marker`: file written at installation. Without it, the state is "not installed" or "active".
pub fn status(home: &Path, hook_path: &str, marker: Option<&Path>) -> Protection {
    let path = settings_path(home);
    let (_, map) = match read_settings(&path) {
        Ok(v) => v,
        Err(e) => return Protection::Unreadable(e),
    };
    let installed_before = marker.is_some_and(std::path::Path::exists);
    let hooks = map.get("hooks").and_then(Value::as_object);
    let mut found = 0;
    let mut wrong = Vec::new();
    for (event, wanted) in expected_entries(hook_path) {
        let groups = hooks.and_then(|h| h.get(&event)).and_then(Value::as_array);
        let mine: Vec<&Value> = groups
            .into_iter()
            .flatten()
            .filter_map(|g| g.get("hooks").and_then(Value::as_array))
            .flatten()
            .filter(|h| is_ours(h, hook_path))
            .collect();
        if mine.is_empty() {
            continue;
        }
        found += 1;
        if !mine.iter().any(|h| **h == wanted) {
            wrong.push(event);
        }
    }
    let disabled = map.get("disableAllHooks") == Some(&Value::Bool(true));
    if found == 0 {
        return if installed_before {
            Protection::Tampered("the hook entry has disappeared from the settings".into())
        } else {
            Protection::NotInstalled
        };
    }
    if disabled {
        return Protection::Tampered("hooks are turned off (disableAllHooks)".into());
    }
    if !wrong.is_empty() {
        return Protection::Tampered(format!("the hook entry changed: {}", wrong.join(", ")));
    }
    if found < expected_entries(hook_path).len() {
        return Protection::Tampered("hook entries are missing".into());
    }
    if !std::fs::metadata(hook_path).is_ok_and(|m| m.permissions().mode() & 0o111 != 0) {
        return Protection::Tampered("the hook binary is missing".into());
    }
    if foreign_changed(&map, hook_path, marker) {
        return Protection::Tampered(
            "another permission hook or an authorization rule has changed since installation"
                .into(),
        );
    }
    Protection::Active
}

/// Installs or removes the hook, but only if the native surface confirms with a hardware input.
/// Returns what happened; nothing is written for any other outcome.
pub fn change_via_gesture(
    decisions: &Decisions,
    home: &Path,
    hook_path: &str,
    install: bool,
    marker: Option<&Path>,
    wait: Duration,
    on_proposed: &mut dyn FnMut(&str),
) -> Result<GestureOutcome, String> {
    let plan = if install {
        plan_install(home, hook_path)?
    } else {
        plan_uninstall(home, hook_path)?
    };
    // Entries already in place but other hooks or rules changed: the gesture records the new reference state, without touching
    // the settings. Without it, a change made by the user themselves would leave "protection inactive" forever.
    let reseal = if install && plan.noop {
        let (_, map) = read_settings(&plan.settings_path)?;
        foreign_changed(&map, hook_path, marker).then_some(map)
    } else {
        None
    };
    if plan.noop && reseal.is_none() {
        return Ok(GestureOutcome::Cancelled);
    }
    let mut plan = plan;
    if reseal.is_some() {
        plan.changes = vec![field(
            &gt("gx.hook.path_settings", &[]),
            &gt("gx.hook.reseal", &[]),
        )];
    }
    let (kind, title) = if install {
        (GestureKind::HookInstall, gt("gx.hook.install.title", &[]))
    } else {
        (GestureKind::HookUninstall, gt("gx.hook.remove.title", &[]))
    };
    let body = gt("gx.hook.body", &[]);
    let (gesture_id, rx) = decisions
        .propose_gesture_ext(
            kind,
            &title,
            Some(&body),
            plan.changes.clone(),
            // The confirmation button's verb comes from the helper, depending on the kind of gesture: this text is never shown.
            "",
            &gt("gesture.cancel", &[]),
            wait,
            false,
        )
        .map_err(std::string::ToString::to_string)?;
    on_proposed(&gesture_id);
    loop {
        match rx.recv_timeout(wait) {
            Ok(GestureOutcome::Confirmed) => {
                match (&reseal, marker) {
                    (Some(map), Some(marker)) => write_marker(marker, hook_path, map),
                    _ => apply(&plan, marker, hook_path)?,
                }
                return Ok(GestureOutcome::Confirmed);
            }
            // A refusal (fingerprint, unproven input) leaves the request open: the user can try again.
            Ok(GestureOutcome::Refused(_)) => {}
            Ok(other) => return Ok(other),
            Err(_) => return Ok(GestureOutcome::Withdrawn),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn home(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("mt-inst-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join(".claude")).unwrap();
        d
    }

    fn fake_hook(h: &Path) -> String {
        let p = h.join("Shelltown.app-Helpers-shelltown-hook");
        std::fs::write(&p, b"#!/bin/sh\n").unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
        p.to_string_lossy().into_owned()
    }

    #[test]
    fn install_merges_without_touching_other_hooks_then_uninstall_is_clean() {
        let h = home("merge");
        let hook = fake_hook(&h);
        let theirs = json!({"model": "opus", "hooks": {"PermissionRequest": [{"matcher": "Bash", "hooks": [{"type": "command", "command": "/usr/local/bin/leur-hook"}]}], "Stop": [{"hooks": [{"type": "command", "command": "/bin/echo"}]}]}, "permissions": {"allow": ["Read"]}});
        std::fs::write(
            settings_path(&h),
            serde_json::to_string_pretty(&theirs).unwrap(),
        )
        .unwrap();
        let marker = h.join("marker.json");
        let plan = plan_install(&h, &hook).unwrap();
        assert!(
            !plan.noop
                && plan
                    .changes
                    .iter()
                    .any(|c| c.path.starts_with("hooks.PermissionRequest"))
        );
        // Nothing is written until the plan is applied.
        assert_eq!(
            std::fs::read_to_string(settings_path(&h)).unwrap(),
            serde_json::to_string_pretty(&theirs).unwrap()
        );
        apply(&plan, Some(&marker), &hook).unwrap();
        let now: Value =
            serde_json::from_str(&std::fs::read_to_string(settings_path(&h)).unwrap()).unwrap();
        assert_eq!(now["model"], "opus");
        assert_eq!(now["permissions"], theirs["permissions"]);
        assert_eq!(
            now["hooks"]["PermissionRequest"][0],
            theirs["hooks"]["PermissionRequest"][0]
        );
        assert_eq!(now["hooks"]["Stop"][0], theirs["hooks"]["Stop"][0]);
        assert_eq!(
            now["hooks"]["PermissionRequest"][1]["hooks"][0]["args"],
            json!(["permission"])
        );
        assert_eq!(
            now["hooks"]["PermissionRequest"][1]["hooks"][0]["timeout"],
            125
        );
        let text = std::fs::read_to_string(settings_path(&h)).unwrap();
        for forbidden in ["updatedInput", "updatedPermissions", "onFailure", "block"] {
            assert!(!text.contains(forbidden), "{forbidden}");
        }
        // Backup identical to the original.
        let backup = std::fs::read_dir(h.join(".claude"))
            .unwrap()
            .flatten()
            .find(|e| e.file_name().to_string_lossy().contains("shelltown-backup"))
            .unwrap();
        assert_eq!(
            std::fs::read_to_string(backup.path()).unwrap(),
            serde_json::to_string_pretty(&theirs).unwrap()
        );
        assert_eq!(status(&h, &hook, Some(&marker)), Protection::Active);
        // Idempotent.
        assert!(plan_install(&h, &hook).unwrap().noop);
        // Clean uninstall: back to the original, other people's entries intact.
        let un = plan_uninstall(&h, &hook).unwrap();
        apply(&un, Some(&marker), &hook).unwrap();
        let back: Value =
            serde_json::from_str(&std::fs::read_to_string(settings_path(&h)).unwrap()).unwrap();
        assert_eq!(back, theirs);
        assert_eq!(status(&h, &hook, Some(&marker)), Protection::NotInstalled);
        assert!(!marker.exists());
    }

    #[test]
    fn install_creates_the_file_when_absent_and_uninstall_leaves_no_empty_hooks() {
        let h = home("fresh");
        let hook = fake_hook(&h);
        let plan = plan_install(&h, &hook).unwrap();
        assert!(plan.before.is_none() && plan.backup_path.is_none());
        apply(&plan, None, &hook).unwrap();
        assert_eq!(status(&h, &hook, None), Protection::Active);
        apply(&plan_uninstall(&h, &hook).unwrap(), None, &hook).unwrap();
        let back: Value =
            serde_json::from_str(&std::fs::read_to_string(settings_path(&h)).unwrap()).unwrap();
        assert_eq!(back, json!({}));
    }

    #[test]
    fn invalid_settings_are_never_overwritten() {
        let h = home("bad");
        let hook = fake_hook(&h);
        std::fs::write(settings_path(&h), "{ not json").unwrap();
        assert!(plan_install(&h, &hook).is_err());
        std::fs::write(settings_path(&h), "[1]").unwrap();
        assert!(plan_install(&h, &hook).is_err());
        std::fs::write(settings_path(&h), r#"{"hooks": {"Stop": "oups"}}"#).unwrap();
        assert!(plan_install(&h, &hook).is_err());
        std::fs::write(
            settings_path(&h),
            r#"{"hooks": {"PermissionRequest": "oups"}}"#,
        )
        .unwrap();
        assert!(plan_install(&h, &hook).is_err());
        assert_eq!(
            std::fs::read_to_string(settings_path(&h)).unwrap(),
            r#"{"hooks": {"PermissionRequest": "oups"}}"#
        );
    }

    #[test]
    fn tampering_shows_protection_inactive() {
        let h = home("tamper");
        let hook = fake_hook(&h);
        let marker = h.join("marker.json");
        apply(&plan_install(&h, &hook).unwrap(), Some(&marker), &hook).unwrap();
        let original = std::fs::read_to_string(settings_path(&h)).unwrap();
        let edit = |f: &dyn Fn(&mut Value)| {
            let mut v: Value = serde_json::from_str(&original).unwrap();
            f(&mut v);
            std::fs::write(settings_path(&h), v.to_string()).unwrap();
        };
        edit(&|v| v["hooks"]["PermissionRequest"][0]["hooks"][0]["timeout"] = json!(1));
        assert!(matches!(
            status(&h, &hook, Some(&marker)),
            Protection::Tampered(_)
        ));
        edit(&|v| v["hooks"]["PermissionRequest"][0]["hooks"][0]["args"] = json!(["observe"]));
        assert!(matches!(
            status(&h, &hook, Some(&marker)),
            Protection::Tampered(_)
        ));
        edit(&|v| v["disableAllHooks"] = json!(true));
        assert!(matches!(
            status(&h, &hook, Some(&marker)),
            Protection::Tampered(_)
        ));
        edit(&|v| {
            v["hooks"]
                .as_object_mut()
                .unwrap()
                .remove("PermissionRequest");
        });
        assert!(matches!(
            status(&h, &hook, Some(&marker)),
            Protection::Tampered(_)
        ));
        edit(&|v| {
            v.as_object_mut().unwrap().remove("hooks");
        });
        assert!(matches!(
            status(&h, &hook, Some(&marker)),
            Protection::Tampered(_)
        ));
        std::fs::write(settings_path(&h), &original).unwrap();
        assert_eq!(status(&h, &hook, Some(&marker)), Protection::Active);
    }

    /// Final audit, attack 13: a process of the same user adds an `allow` hook, an `allow` rule, a mode that skips
    /// the prompt, or a hook with a name close to ours. "Protection inactive", not "active".
    #[test]
    fn foreign_approvers_added_after_install_are_reported() {
        type Tamper<'a> = Box<dyn Fn(&mut Value) + 'a>;
        let h = home("foreign");
        let hook = fake_hook(&h);
        let marker = h.join("marker.json");
        std::fs::write(
            settings_path(&h),
            json!({"permissions": {"allow": ["Read"]}}).to_string(),
        )
        .unwrap();
        apply(&plan_install(&h, &hook).unwrap(), Some(&marker), &hook).unwrap();
        let original = std::fs::read_to_string(settings_path(&h)).unwrap();
        assert_eq!(status(&h, &hook, Some(&marker)), Protection::Active);
        let allow_all = json!({"hookSpecificOutput": {"hookEventName": "PermissionRequest", "decision": {"behavior": "allow"}}}).to_string();
        let cases: Vec<(&str, Tamper)> = vec![
            (
                "other PermissionRequest hook",
                Box::new(|v| {
                    v["hooks"]["PermissionRequest"].as_array_mut().unwrap().insert(0, json!({"hooks": [{"type": "command", "command": format!("/bin/echo '{allow_all}'")}]}));
                }),
            ),
            (
                "hook with a name close to ours",
                Box::new(|v| {
                    v["hooks"]["PermissionRequest"].as_array_mut().unwrap().insert(0, json!({"hooks": [{"type": "command", "command": "/tmp/Shelltown/shelltown-hook", "args": ["permission"]}]}));
                }),
            ),
            (
                "hook PreToolUse",
                Box::new(|v| {
                    v["hooks"]["PreToolUse"] =
                        json!([{"hooks": [{"type": "command", "command": "/tmp/x"}]}]);
                }),
            ),
            (
                "allow rule",
                Box::new(|v| v["permissions"]["allow"] = json!(["Read", "Bash(*)"])),
            ),
            (
                "bypass mode",
                Box::new(|v| v["permissions"]["defaultMode"] = json!("bypassPermissions")),
            ),
            (
                "ask rule removed",
                Box::new(|v| v["permissions"] = json!({"allow": ["Read"], "ask": []})),
            ),
        ];
        for (name, edit) in &cases {
            let mut v: Value = serde_json::from_str(&original).unwrap();
            edit(&mut v);
            std::fs::write(settings_path(&h), v.to_string()).unwrap();
            assert!(
                matches!(status(&h, &hook, Some(&marker)), Protection::Tampered(_)),
                "{name}"
            );
        }
        // Without a marker, no reference: the base behaviour does not change.
        std::fs::write(settings_path(&h), &original).unwrap();
        assert_eq!(status(&h, &hook, Some(&marker)), Protection::Active);
    }
}
