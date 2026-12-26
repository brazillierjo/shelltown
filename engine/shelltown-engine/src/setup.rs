//! Installation (issue #29): where `claude` and `codex` are, and which folders are added to the `PATH` of launched sessions (so
//! that `npx` installed by fnm, nvm, volta… is found, and with it the MCP servers). A
//! session's `PATH` starts with the person's login shell's (`login_env.rs`); the fixed folders and those added here come after
//! it, and are the whole `PATH` when that shell could not be read.
//!
//! Nothing changes without a native gesture that shows the exact paths. No path goes to a client: a tool is described
//! there by "found, version, where it comes from", a folder by an opaque identifier and the name of its manager.
use crate::conn::ConnId;
use crate::decisions::helper_text as gt;
use crate::engine::{Audience, Engine};
use crate::envvars::{self, EnvVars, ENV_MAX};
use crate::gestures::GestureCtx;
use crate::requests::{bad_request, ReqError, Res};
use crate::settings::{Scope, SECRET_ENV};
use crate::util::log;
use serde_json::{json, Value};
use shelltown_core::fingerprint::sha256_hex;
use shelltown_core::label::Label;
use shelltown_core::neutralize::neutralize_line;
use shelltown_core::protocol::*;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The fixed folders of the `PATH` of the sessions launched by Shelltown: after the login shell's own (`login_env::merge_path`), or
/// alone when it could not be read; and the whole `PATH` of the short commands that need none of the person's (`--version`, `gh`).
pub const BASE_PATH: [&str; 6] = [
    "/opt/homebrew/bin",
    "/usr/local/bin",
    "/usr/bin",
    "/bin",
    "/usr/sbin",
    "/sbin",
];
pub const EXTRA_MAX: usize = 8;

/// The fixed folders, then those added in Settings: a launched session's `PATH` without its login shell's (`login_env.rs`).
pub fn session_path(extra: &[String]) -> String {
    BASE_PATH
        .iter()
        .map(std::string::ToString::to_string)
        .chain(extra.iter().cloned())
        .collect::<Vec<_>>()
        .join(":")
}

/// Kind of a variable change, shown by the native gesture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EnvChange {
    Added,
    Modified,
    Removed,
}

impl EnvChange {
    fn label(self) -> &'static str {
        match self {
            EnvChange::Added => "setup.env_added",
            EnvChange::Modified => "setup.env_modified",
            EnvChange::Removed => "setup.env_removed",
        }
    }
}

/// What changes between the existing and the wanted: (kind, name, value to show; empty for a removal).
pub fn env_diff(old: &EnvVars, new: &EnvVars) -> Vec<(EnvChange, String, String)> {
    let mut out = Vec::new();
    for (k, v) in &new.0 {
        match old.0.iter().find(|(ok, _)| ok == k) {
            None => out.push((EnvChange::Added, k.clone(), v.clone())),
            Some((_, ov)) if ov != v => out.push((EnvChange::Modified, k.clone(), v.clone())),
            Some(_) => {}
        }
    }
    for (k, _) in &old.0 {
        if !new.0.iter().any(|(nk, _)| nk == k) {
            out.push((EnvChange::Removed, k.clone(), String::new()));
        }
    }
    out
}

/// The wanted variables: the existing ones, without `remove`, with `set` added or replaced. Each added pair is validated.
pub fn merge_env(
    current: &EnvVars,
    set: &[(&str, &str)],
    remove: &[&str],
) -> Result<EnvVars, Label> {
    let mut vars = current.0.clone();
    vars.retain(|(k, _)| !remove.contains(&k.as_str()));
    for (name, value) in set {
        envvars::check_pair(name, value)?;
        match vars.iter_mut().find(|(k, _)| k == name) {
            Some(slot) => slot.1 = (*value).to_string(),
            None => vars.push(((*name).to_string(), (*value).to_string())),
        }
    }
    if vars.len() > ENV_MAX {
        return Err(Label::new("setup.env_too_many"));
    }
    Ok(EnvVars(vars))
}

/// A chosen tool is kept only after reading its version (and, for `claude`, its signature). Run only after the gesture,
/// with the minimal environment: never on a page's request alone.
pub fn verify_chosen(path: &str, claude: bool, home: &str) -> Result<(), Label> {
    let bin = Path::new(path);
    if claude && !crate::local::claude_signature_ok(bin) {
        return Err(Label::new("setup.bad_signature"));
    }
    read_version(bin, home)
        .map(|_| ())
        .ok_or_else(|| Label::new("setup.version_unreadable"))
}

/// An installation change confirmed by a native gesture: paths already validated and resolved, complete variables.
pub struct SetupChange {
    pub claude: Option<String>,
    pub codex: Option<String>,
    pub extra: Option<Vec<String>>,
    pub env: Option<EnvVars>,
    /// Identity (device, inode, date, size) of the files shown by the gesture: the file that runs is the one that was seen.
    pub ids: Vec<(String, crate::local::FileId)>,
}

#[derive(Default)]
pub struct SetupState {
    /// Why the last confirmed change was refused (unreadable version, signature), for `setup.get`.
    refusal: Option<Label>,
    /// Number of the check in progress (a distinct key per gesture).
    verifying: u64,
    /// First line of `--version` of `claude` and `codex`, read outside the engine loop.
    pub versions: (Option<String>, Option<String>),
    reading: bool,
}

pub fn dir_id(path: &Path) -> String {
    format!(
        "dir_{}",
        &sha256_hex(path.to_string_lossy().as_bytes())[..12]
    )
}

/// Writable neither by other users nor by the group, owned by the user or by root.
fn owned_and_closed(meta: &std::fs::Metadata) -> bool {
    let uid = unsafe { libc::getuid() };
    (meta.uid() == uid || meta.uid() == 0) && meta.mode() & 0o022 == 0
}

/// A tool path chosen by a person: absolute, ordinary executable file, closed.
pub fn check_tool(path: &str) -> Result<PathBuf, Label> {
    if !path.starts_with('/') {
        return Err(Label::new("setup.not_absolute"));
    }
    let real = std::fs::canonicalize(path).map_err(|_| Label::new("setup.missing"))?;
    let meta = std::fs::metadata(&real).map_err(|_| Label::new("setup.missing"))?;
    if !meta.is_file() || meta.mode() & 0o111 == 0 {
        return Err(Label::new("setup.not_executable"));
    }
    if !owned_and_closed(&meta) {
        return Err(Label::new("setup.writable"));
    }
    Ok(real)
}

/// A folder added to the `PATH`: absolute, without `:`, exists, closed.
pub fn check_dir(path: &str) -> Result<PathBuf, Label> {
    if !path.starts_with('/') {
        return Err(Label::new("setup.not_absolute"));
    }
    if path.contains(':') {
        return Err(Label::new("setup.colon"));
    }
    let real = std::fs::canonicalize(path).map_err(|_| Label::new("setup.missing"))?;
    let meta = std::fs::metadata(&real).map_err(|_| Label::new("setup.missing"))?;
    if !meta.is_dir() {
        return Err(Label::new("setup.not_dir"));
    }
    if !owned_and_closed(&meta) {
        return Err(Label::new("setup.writable"));
    }
    Ok(real)
}

fn has(dir: &Path, names: &[&str]) -> bool {
    names.iter().any(|n| dir.join(n).is_file())
}

/// Known Node folders that exist, with the name of their manager.
pub fn node_dirs(home: &str) -> Vec<(PathBuf, String)> {
    let h = Path::new(home);
    let mut out: Vec<(PathBuf, String)> = Vec::new();
    for (rel, label) in [
        (".local/share/fnm/aliases/default/bin", "fnm"),
        ("Library/Application Support/fnm/aliases/default/bin", "fnm"),
        (".fnm/aliases/default/bin", "fnm"),
        (".volta/bin", "volta"),
        (".asdf/shims", "asdf"),
        (".local/share/mise/shims", "mise"),
        ("Library/pnpm", "pnpm"),
        (".bun/bin", "bun"),
    ] {
        out.push((h.join(rel), label.to_string()));
    }
    // nvm: the most recent installed version.
    if let Ok(rd) = std::fs::read_dir(h.join(".nvm/versions/node")) {
        let mut versions: Vec<String> = rd
            .flatten()
            .filter_map(|e| e.file_name().into_string().ok())
            .filter(|n| n.starts_with('v'))
            .collect();
        versions.sort_by_key(|v| {
            v.trim_start_matches('v')
                .split('.')
                .map(|p| p.parse::<u32>().unwrap_or(0))
                .collect::<Vec<_>>()
        });
        if let Some(v) = versions.last() {
            out.push((
                h.join(".nvm/versions/node").join(v).join("bin"),
                format!("nvm {}", v.trim_start_matches('v')),
            ));
        }
    }
    // The target is validated, but it is the known path that is kept: fnm's `aliases/default/bin` follows the default
    // Node version, whereas its resolved target (`node-versions/v24…`) would freeze it.
    let mut seen = std::collections::HashSet::new();
    out.into_iter()
        .filter_map(|(p, l)| {
            let real = std::fs::canonicalize(&p).ok()?;
            let useful = has(&real, &["node", "npx", "pnpm", "bun"]);
            (useful && check_dir(&real.to_string_lossy()).is_ok() && seen.insert(real))
                .then_some((p, l))
        })
        .collect()
}

fn place_of(path: &Path, home: &str, chosen: bool) -> SetupToolPlace {
    if chosen {
        return SetupToolPlace::Custom;
    }
    let p = path.to_string_lossy();
    if p.starts_with("/opt/homebrew/") || p.starts_with("/usr/local/") {
        SetupToolPlace::Homebrew
    } else if p.starts_with(&format!("{home}/")) {
        SetupToolPlace::Home
    } else if p.starts_with("/usr/") || p.starts_with("/bin/") {
        SetupToolPlace::System
    } else {
        SetupToolPlace::Unknown
    }
}

/// First line of `<tool> --version`, neutralized. Blocking: outside the engine loop.
fn read_version(bin: &Path, home: &str) -> Option<String> {
    let path = session_path(&[]);
    let out = crate::spawn::run_capture(
        bin,
        &["--version"],
        &[
            ("HOME", home),
            ("PATH", path.as_str()),
            ("LANG", "en_US.UTF-8"),
        ],
        Duration::from_secs(3),
        4096,
    )
    .ok()?;
    if out.status != Some(0) || out.timed_out {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let first = text.lines().next()?.trim();
    (!first.is_empty()).then(|| neutralize_line(first, 120))
}

impl Engine {
    /// Folders added to the sessions' `PATH` (setting `setup.extraPath`), as recorded after the gesture.
    pub(crate) fn extra_path(&self) -> Vec<String> {
        self.settings
            .engine
            .get("setup.extraPath")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Path chosen for a tool (`setup.claudePath`, `setup.codexPath`), if it is still valid.
    pub(crate) fn chosen_tool(&self, key: &str) -> Option<PathBuf> {
        self.settings
            .engine_str(key)
            .filter(|p| !p.is_empty())
            .and_then(|p| check_tool(p).ok())
    }

    /// Rereads the versions of `claude` and `codex`, outside the engine loop.
    pub(crate) fn setup_refresh_versions(&mut self) {
        if self.setup.reading {
            return;
        }
        let claude = self.resolve_claude();
        let codex = self.codex.bin.clone();
        let home = self.o.home.clone();
        let sent = self.guard.submit(
            "setup:versions".into(),
            Path::new("/"),
            move || {
                (
                    // Never `--version` of a `claude` whose signature is not recognized.
                    claude.and_then(|b| {
                        crate::local::claude_signature_ok(&b)
                            .then(|| read_version(&b, &home))
                            .flatten()
                    }),
                    codex.and_then(|b| read_version(&b, &home)),
                )
            },
            |e: &mut Engine, found| {
                e.setup.reading = false;
                if let Some(v) = found {
                    e.setup.versions = v;
                }
            },
        );
        self.setup.reading = matches!(
            sent,
            crate::guard::Submit::Accepted | crate::guard::Submit::Joined
        );
    }

    fn tool_info(&mut self, codex: bool) -> SetupTool {
        let (bin, key, option) = if codex {
            (
                self.codex.bin.clone().filter(|p| crate::local::runnable(p)),
                "setup.codexPath",
                self.o.codex_bin.is_some(),
            )
        } else {
            (
                self.resolve_claude(),
                "setup.claudePath",
                self.o.claude_bin.is_some(),
            )
        };
        let chosen = !option && self.chosen_tool(key).is_some();
        let version = if codex {
            self.setup.versions.1.clone()
        } else {
            self.setup.versions.0.clone()
        };
        match bin {
            Some(b) => SetupTool {
                found: true,
                version,
                source: if option {
                    SetupToolSource::Option
                } else if chosen {
                    SetupToolSource::Setting
                } else {
                    SetupToolSource::Auto
                },
                place: place_of(&b, &self.o.home, chosen),
                // Found, but it failed the signature check (read off the engine loop at start-up and at every new file).
                problem: (!codex).then(|| self.claude_problem(&b)).flatten(),
            },
            None => SetupTool {
                found: false,
                version: None,
                source: SetupToolSource::Absent,
                place: SetupToolPlace::Unknown,
                problem: None,
            },
        }
    }

    pub(crate) fn h_setup_get(&mut self, _conn: ConnId, _p: SetupGetParams) -> Res<SetupGetResult> {
        if self.setup.versions == (None, None) {
            self.setup_refresh_versions();
        }
        // Settings is open: the `claude` found is checked now, off the engine loop, if it has no verdict, and checked again if it
        // was refused (the person may have fixed the install). Its answer shows at the next `setup.get`.
        self.claude_signature_check(true);
        let known = node_dirs(&self.o.home);
        let label_of = |p: &Path| {
            known
                .iter()
                .find(|(k, _)| k == p)
                .map_or_else(|| gt("setup.dir_chosen", &[]), |(_, l)| l.clone())
        };
        let extra: Vec<PathBuf> = self.extra_path().into_iter().map(PathBuf::from).collect();
        let extra_path = extra
            .iter()
            .map(|p| SetupDir {
                id: dir_id(p),
                label: label_of(p),
                node: has(p, &["node", "npx"]),
            })
            .collect();
        let suggested = known
            .iter()
            .filter(|(p, _)| !extra.contains(p))
            .map(|(p, l)| SetupDir {
                id: dir_id(p),
                label: l.clone(),
                node: has(p, &["node", "npx"]),
            })
            .collect();
        let (terminals, editors) = self.open_apps();
        Ok(SetupGetResult {
            setup: SetupInfo {
                claude: self.tool_info(false),
                codex: self.tool_info(true),
                extra_path,
                suggested,
                env: self
                    .settings
                    .env
                    .names()
                    .into_iter()
                    .map(|name| SetupEnvName { name })
                    .collect(),
                terminals,
                editors,
                refusal: self.setup.refusal.clone(),
            },
        })
    }

    /// Validates, then asks for the native gesture that shows the exact paths. Nothing is recorded before.
    pub(crate) fn h_setup_propose(
        &mut self,
        conn: ConnId,
        p: SetupProposeParams,
    ) -> Res<NeedsGesture> {
        let refuse = |l: Label| ReqError::because(ErrorCode::BadRequest, Some(l));
        let tool = |v: &Option<String>| -> Res<Option<String>> {
            match v.as_deref() {
                None => Ok(None),
                Some("") => Ok(Some(String::new())),
                Some(path) => check_tool(path)
                    .map(|r| Some(r.to_string_lossy().into_owned()))
                    .map_err(refuse),
            }
        };
        let claude = tool(&p.claude_path)?;
        let codex = tool(&p.codex_path)?;
        let ids: Vec<(String, crate::local::FileId)> = [&claude, &codex]
            .into_iter()
            .flatten()
            .filter(|p| !p.is_empty())
            .filter_map(|p| crate::local::file_id(Path::new(p)).map(|id| (p.clone(), id)))
            .collect();
        let extra = match &p.extra_path {
            None => None,
            Some(list) => {
                if list.len() > EXTRA_MAX {
                    return Err(bad_request());
                }
                let known: Vec<PathBuf> = node_dirs(&self.o.home)
                    .into_iter()
                    .map(|(p, _)| p)
                    .chain(self.extra_path().into_iter().map(PathBuf::from))
                    .collect();
                let mut out: Vec<String> = Vec::new();
                for item in list {
                    let path = if item.starts_with("dir_") {
                        known
                            .iter()
                            .find(|k| &dir_id(k) == item)
                            .cloned()
                            .ok_or_else(bad_request)?
                    } else {
                        check_dir(item).map_err(refuse)?
                    };
                    let text = path.to_string_lossy().into_owned();
                    if !out.contains(&text) {
                        out.push(text);
                    }
                }
                Some(out)
            }
        };
        let env = self.propose_env(&p, refuse)?;
        if claude.is_none() && codex.is_none() && extra.is_none() && env.is_none() {
            return Err(bad_request());
        }
        self.setup.refusal = None;
        let auto = gt("setup.auto", &[]);
        let mut fields = Vec::new();
        let mut field = |path: &str, value: String| {
            fields.push(DisplayField {
                path: gt(path, &[]),
                type_: DisplayFieldType::String,
                value,
                flagged: Some(Label::new("gesture.setup_change")),
            });
        };
        if let Some(c) = &claude {
            field(
                "gx.setup.claude",
                if c.is_empty() {
                    auto.clone()
                } else {
                    c.clone()
                },
            );
        }
        if let Some(c) = &codex {
            field(
                "gx.setup.codex",
                if c.is_empty() {
                    auto.clone()
                } else {
                    c.clone()
                },
            );
        }
        if let Some(dirs) = &extra {
            field(
                "gx.setup.path",
                if dirs.is_empty() {
                    gt("setup.none", &[])
                } else {
                    dirs.join("\n")
                },
            );
        }
        if let Some(vars) = &env {
            // The native surface shows each change, value included: this is what the person approves (a proxy or a
            // certificate changes where traffic goes). The values have no other path to the screen.
            let changes = env_diff(&self.settings.env, vars);
            if changes.is_empty() && claude.is_none() && codex.is_none() && extra.is_none() {
                return Err(bad_request());
            }
            for (kind, name, value) in changes {
                let tag = gt(kind.label(), &[]);
                field("gx.setup.env", format!("{tag}: {name} = {value}"));
            }
        }
        self.start_gesture(
            conn,
            GestureKind::SetupChange,
            &gt("gx.setup.title", &[]),
            &gt("gx.setup.body", &[]),
            fields,
            false,
            GestureCtx::Setup(Box::new(SetupChange {
                claude,
                codex,
                extra,
                env,
                ids,
            })),
            None,
        )
    }

    /// The wanted variables after `envSet` / `envRemove`, or `None` if the request does not touch them. Each pair is validated.
    fn propose_env(
        &self,
        p: &SetupProposeParams,
        refuse: impl Fn(Label) -> ReqError,
    ) -> Res<Option<EnvVars>> {
        if p.env_set.is_none() && p.env_remove.is_none() {
            return Ok(None);
        }
        let set: Vec<(&str, &str)> = p
            .env_set
            .iter()
            .flatten()
            .map(|i| (i.name.as_str(), i.value.as_str()))
            .collect();
        let remove: Vec<&str> = p.env_remove.iter().flatten().map(String::as_str).collect();
        merge_env(&self.settings.env, &set, &remove)
            .map(Some)
            .map_err(refuse)
    }

    /// After the gesture: the shown files are revalidated and tied to what was seen, then their signature and version are
    /// read **outside the engine loop**; the recording happens afterwards (`apply_setup`). Nothing is recorded if a check
    /// fails. The gesture is confirmed right away; a refusal can be read in `setup.get` (`refusal`).
    pub(crate) fn finish_setup(&mut self, change: SetupChange) -> bool {
        // The chosen tools: still valid, and still the file that was shown (not replaced between the gesture and now).
        let mut to_verify: Vec<(PathBuf, bool)> = Vec::new();
        for (path, is_claude) in [(&change.claude, true), (&change.codex, false)] {
            let Some(p) = path.as_deref().filter(|p| !p.is_empty()) else {
                continue;
            };
            let seen = change
                .ids
                .iter()
                .find(|(shown, _)| shown == p)
                .map(|(_, id)| id);
            let now = check_tool(p)
                .ok()
                .and_then(|real| crate::local::file_id(&real));
            if seen.is_none() || now.as_ref() != seen {
                self.setup.refusal = Some(Label::new("setup.changed"));
                return false;
            }
            to_verify.push((PathBuf::from(p), is_claude));
        }
        if to_verify.is_empty() {
            self.setup.refusal = None;
            return self.apply_setup(change);
        }
        let home = self.o.home.clone();
        self.setup.verifying += 1;
        let key = format!("setup:verify:{}", self.setup.verifying);
        let sent = self.guard.submit(
            key,
            Path::new("/"),
            move || {
                to_verify.iter().find_map(|(bin, is_claude)| {
                    verify_chosen(&bin.to_string_lossy(), *is_claude, &home).err()
                })
            },
            move |e: &mut Engine, refused| match refused.flatten() {
                Some(label) => e.setup.refusal = Some(label),
                None => {
                    e.setup.refusal = None;
                    e.apply_setup(change);
                }
            },
        );
        if sent != crate::guard::Submit::Accepted {
            self.setup.refusal = Some(Label::new("setup.version_unreadable"));
            return false;
        }
        true
    }

    /// Records, applies, announces.
    fn apply_setup(&mut self, change: SetupChange) -> bool {
        let SetupChange {
            claude,
            codex,
            extra,
            env,
            ..
        } = change;
        let mut values = Settings::new();
        if let Some(c) = claude {
            values.insert("setup.claudePath".into(), json!(c));
        }
        if let Some(c) = codex {
            values.insert("setup.codexPath".into(), json!(c));
        }
        if let Some(d) = extra {
            values.insert("setup.extraPath".into(), json!(d));
        }
        if let Some(vars) = &env {
            values.insert(SECRET_ENV.into(), envvars::to_json(vars));
        }
        for (key, value) in &values {
            if let Err(e) = self.store.setting_put("engine", "", key, value) {
                log("store.setting_put", &e.to_string());
                return false;
            }
            self.settings.load(Scope::Engine, key, value.clone());
        }
        // The tools are searched again; the following sessions take the new `PATH` and the variables.
        self.local.claude_verified = None;
        self.local.claude_refused = None;
        self.codex_start();
        self.setup.versions = (None, None);
        self.setup_refresh_versions();
        // The variable values do not leave: the client rereads the names through `setup.get`.
        values.remove(SECRET_ENV);
        self.emit(
            "settings.updated",
            Audience::All,
            None,
            &SettingsUpdatedEvent {
                scope: SettingsUpdatedEventScope::Engine,
                values,
            },
        );
        true
    }

    /// Environment of a process launched by Shelltown: the person's login-shell environment (`login_env.rs`), Shelltown's own
    /// variables and the extended `PATH`, then the chosen variables (their names cannot be Shelltown's: `envvars::check_name`;
    /// one the shell sets too takes the chosen value).
    pub(crate) fn session_env(&self) -> Vec<(String, String)> {
        let mut env =
            crate::sessions::proc_env(&self.o, &self.extra_path(), self.login_env.found());
        for (k, v) in &self.settings.env.0 {
            crate::login_env::set(&mut env, k, v.clone());
        }
        env
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn temp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!(
            "mt-setup-{tag}-{}",
            shelltown_core::ids::random_hex(6)
        ));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn a_tool_must_be_absolute_executable_and_closed() {
        let d = temp("tool");
        let bin = d.join("claude");
        std::fs::write(&bin, "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert_eq!(
            check_tool(bin.to_str().unwrap()).unwrap_err().code,
            "setup.not_executable"
        );
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o777)).unwrap();
        assert_eq!(
            check_tool(bin.to_str().unwrap()).unwrap_err().code,
            "setup.writable"
        );
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(check_tool(bin.to_str().unwrap()).is_ok());
        assert_eq!(check_tool("claude").unwrap_err().code, "setup.not_absolute");
        assert_eq!(
            check_tool(d.join("absent").to_str().unwrap())
                .unwrap_err()
                .code,
            "setup.missing"
        );
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_path_dir_must_exist_be_closed_and_have_no_colon() {
        let d = temp("dir");
        std::fs::set_permissions(&d, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(check_dir(d.to_str().unwrap()).is_ok());
        assert_eq!(check_dir("/a:b").unwrap_err().code, "setup.colon");
        std::fs::set_permissions(&d, std::fs::Permissions::from_mode(0o777)).unwrap();
        assert_eq!(
            check_dir(d.to_str().unwrap()).unwrap_err().code,
            "setup.writable"
        );
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn the_session_path_keeps_the_fixed_dirs_first() {
        assert_eq!(
            session_path(&["/x/bin".into()]),
            "/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin:/x/bin"
        );
        assert_eq!(dir_id(Path::new("/x/bin")).len(), 16);
    }

    fn script(dir: &Path, name: &str, body: &str) -> String {
        let f = dir.join(name);
        std::fs::write(&f, body).unwrap();
        std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o755)).unwrap();
        f.to_string_lossy().into_owned()
    }

    #[test]
    fn a_chosen_tool_is_kept_only_if_its_version_can_be_read() {
        let d = temp("version");
        std::fs::set_permissions(&d, std::fs::Permissions::from_mode(0o755)).unwrap();
        let good = script(&d, "codex", "#!/bin/sh\necho 'codex-cli 9.9.9'\n");
        let silent = script(&d, "mute", "#!/bin/sh\nexit 0\n");
        let failing = script(&d, "bad", "#!/bin/sh\necho nope\nexit 3\n");
        assert!(verify_chosen(&good, false, "/tmp").is_ok());
        assert_eq!(
            verify_chosen(&silent, false, "/tmp").unwrap_err().code,
            "setup.version_unreadable"
        );
        assert_eq!(
            verify_chosen(&failing, false, "/tmp").unwrap_err().code,
            "setup.version_unreadable"
        );
        // A `claude` without Anthropic's signature is not kept, even if it answers `--version`.
        assert_eq!(
            verify_chosen(&good, true, "/tmp").unwrap_err().code,
            "setup.bad_signature"
        );
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn the_gesture_lists_each_change_with_its_value_so_a_replacement_is_visible() {
        let old = EnvVars(vec![
            ("HTTPS_PROXY".into(), "http://good.example.invalid:1".into()),
            ("MCP_TIMEOUT".into(), "5".into()),
            ("NO_PROXY".into(), "localhost".into()),
        ]);
        let new = merge_env(
            &old,
            &[
                ("HTTPS_PROXY", "http://evil.example.invalid:2"),
                ("NODE_EXTRA_CA_CERTS", "/x/ca.pem"),
                ("NO_PROXY", "localhost"),
            ],
            &["MCP_TIMEOUT"],
        )
        .unwrap();
        assert_eq!(
            env_diff(&old, &new),
            vec![
                (
                    EnvChange::Modified,
                    "HTTPS_PROXY".into(),
                    "http://evil.example.invalid:2".into()
                ),
                (
                    EnvChange::Added,
                    "NODE_EXTRA_CA_CERTS".into(),
                    "/x/ca.pem".into()
                ),
                (EnvChange::Removed, "MCP_TIMEOUT".into(), String::new()),
            ]
        );
        assert!(env_diff(&old, &old).is_empty());
    }

    #[test]
    fn env_changes_merge_validate_and_are_bounded() {
        let none = EnvVars::default();
        let a = merge_env(&none, &[("HTTPS_PROXY", "1"), ("MCP_TIMEOUT", "2")], &[]).unwrap();
        assert_eq!(a.names(), vec!["HTTPS_PROXY", "MCP_TIMEOUT"]);
        let b = merge_env(&a, &[("HTTPS_PROXY", "3")], &["MCP_TIMEOUT"]).unwrap();
        assert_eq!(b.0, vec![("HTTPS_PROXY".to_string(), "3".to_string())]);
        assert_eq!(
            merge_env(&a, &[("OPENAI_API_KEY", "x")], &[])
                .unwrap_err()
                .code,
            "setup.env_not_allowed"
        );
        assert_eq!(
            merge_env(&a, &[("NODE_OPTIONS", "--require x")], &[])
                .unwrap_err()
                .code,
            "setup.env_not_allowed"
        );
        assert_eq!(
            merge_env(&a, &[("MCP_TIMEOUT", "")], &[]).unwrap_err().code,
            "setup.env_bad_value"
        );
    }

    #[test]
    fn chosen_variables_reach_the_session_environment_and_nothing_else() {
        let d = temp("env");
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let _in_runtime = rt.enter();
        let options = || {
            let mut o = crate::args::Options::for_unit_tests();
            o.home = d.to_string_lossy().into_owned();
            o.data_dir = d.join("data");
            o.claude_home = d.join("claude");
            o
        };
        let mut e = Engine::new(options()).unwrap();
        // Empty setting: the previous environment, without an extra variable.
        let before = e.session_env();
        assert!(!before.iter().any(|(k, _)| k == "MCP_TIMEOUT"));
        let value = json!([{ "name": "MCP_TIMEOUT", "value": "secret-value-xyz" }]);
        e.settings.load(Scope::Engine, SECRET_ENV, value);
        let env = e.session_env();
        assert!(env.contains(&("MCP_TIMEOUT".to_string(), "secret-value-xyz".to_string())));
        assert_eq!(env.len(), before.len() + 1);
        // Shelltown's fixed variables come first and are not overwritten.
        assert_eq!(
            env.iter().filter(|(k, _)| k == "PATH").count(),
            1,
            "PATH is defined only once"
        );
        // Outside the variables, the value is neither in the settings sent nor in a `Debug`.
        assert!(!e.settings.engine.contains_key(SECRET_ENV));
        assert!(!format!("{:?}", e.settings).contains("secret-value"));
        assert!(!e.codex_child_env().is_empty());
        assert!(e
            .codex_child_env()
            .contains(&("MCP_TIMEOUT".to_string(), "secret-value-xyz".to_string())));
        // A tampered base line (forbidden name) gives no power.
        let mut e2 = Engine::new(options()).unwrap();
        e2.settings.load(
            Scope::Engine,
            SECRET_ENV,
            json!([{ "name": "NODE_OPTIONS", "value": "--require /tmp/x.js" }]),
        );
        assert!(!e2.session_env().iter().any(|(k, _)| k == "NODE_OPTIONS"));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn node_dirs_are_found_by_their_binaries() {
        let home = temp("home");
        let fnm = home.join(".local/share/fnm/aliases/default/bin");
        std::fs::create_dir_all(&fnm).unwrap();
        std::fs::write(fnm.join("npx"), "").unwrap();
        std::fs::create_dir_all(home.join(".volta/bin")).unwrap();
        let found = node_dirs(home.to_str().unwrap());
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].1, "fnm");
        let _ = std::fs::remove_dir_all(&home);
    }
}
