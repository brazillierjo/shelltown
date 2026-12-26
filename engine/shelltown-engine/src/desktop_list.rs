//! Shelltown's Claude Code sessions in the Claude app's own list (issue 103). The app lists only the sessions of its index
//! (`Application Support/Claude/claude-code-sessions/<account>/<org>/local_*.json`), a session started with `claude` in any
//! terminal included. With the person's consent, given once on the notch (`claude.desktopListing`), Shelltown adds one new file
//! there for each Claude Code session it runs: those running when the consent is given, each one it starts, and each one it resumes
//! in place, so the app lists it and can resume it. It never changes or removes a file of the app's own (decision 0016 still holds
//! for those), creates its own with `O_EXCL`, follows no link, and writes nothing while the consent is off.
//!
//! Never two entries for one CLI session: before writing, the index folder's `local_*.json` files are read off the engine loop
//! (no link followed, at most `desktop::FILES_MAX` files and `desktop::TOTAL_MAX` bytes; one that cannot be read within those
//! bounds stops the writes of that pass, as it might name the session), and what was listed this run is kept in memory, claimed
//! on the engine's thread before the write, so two passes never carry the same session.
use crate::conn::ConnId;
use crate::decisions::helper_text as gt;
use crate::engine::{Audience, Engine, PRINCIPAL};
use crate::gestures::GestureCtx;
use crate::requests::Res;
use crate::util::{log, now_ms};
use serde_json::{json, Value};
use shelltown_core::desktop;
use shelltown_core::ids::random_hex;
use shelltown_core::protocol::*;
use shelltown_core::safeio::open_regular;

use std::collections::HashSet;
use std::io::{Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

/// The consent: on only after its native gesture.
pub(crate) const SETTING: &str = "claude.listInDesktop";
/// Where the app keeps its index, under the person's home.
const INDEX: &str = "Library/Application Support/Claude/claude-code-sessions";

/// The folders right under `dir`, real ones only (a link is never followed).
fn real_dirs(dir: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(dir)
        .map(|rd| {
            rd.flatten()
                .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
                .map(|e| e.path())
                .take(16)
                .collect()
        })
        .unwrap_or_default()
}

/// The index folder of the account the app is used with: the `<account>/<org>` folder written to last.
fn index_dir(root: &Path) -> Option<PathBuf> {
    let mut best: Option<(std::time::SystemTime, PathBuf)> = None;
    for account in real_dirs(root) {
        for org in real_dirs(&account) {
            let Ok(at) = std::fs::symlink_metadata(&org).and_then(|m| m.modified()) else {
                continue;
            };
            if best.as_ref().is_none_or(|(b, _)| at > *b) {
                best = Some((at, org));
            }
        }
    }
    best.map(|(_, dir)| dir)
}

/// A random version-4 UUID, as the app names its own entries.
fn uuid_v4() -> String {
    let h = random_hex(16);
    let variant = ['8', '9', 'a', 'b'][usize::from(h.as_bytes()[16] % 4)];
    format!(
        "{}-{}-4{}-{}{}-{}",
        &h[0..8],
        &h[8..12],
        &h[13..16],
        variant,
        &h[17..20],
        &h[20..32]
    )
}

/// A Claude Code session to list: what its entry says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Listing {
    pub cli: String,
    pub cwd: String,
    pub title: String,
    pub model: Option<String>,
    pub mode: String,
}

impl Listing {
    pub(crate) fn new(
        cli: &str,
        cwd: &str,
        title: Option<&str>,
        model: Option<&str>,
        mode: &str,
    ) -> Listing {
        Listing {
            cli: cli.to_string(),
            cwd: cwd.to_string(),
            title: title.unwrap_or("Shelltown").to_string(),
            model: model.map(str::to_string),
            mode: mode.to_string(),
        }
    }
}

/// The CLI sessions listed during this run (written, or found already there), and those whose write is under way.
#[derive(Default)]
pub struct DesktopListState {
    listed: HashSet<String>,
    next: u64,
}

impl DesktopListState {
    /// The listings not claimed yet, now claimed: a CLI session goes into one write at most, and never again once listed.
    fn claim(&mut self, wanted: Vec<Listing>) -> Vec<Listing> {
        wanted
            .into_iter()
            .filter(|l| crate::sessions::is_uuid(&l.cli) && self.listed.insert(l.cli.clone()))
            .collect()
    }

    /// What a pass did not list is given back: a later pass may list it.
    fn settle(&mut self, claimed: &[String], listed: &[String]) {
        for cli in claimed.iter().filter(|c| !listed.contains(c)) {
            self.listed.remove(cli);
        }
    }
}

/// Does `bytes` hold `needle`?
fn holds(bytes: &[u8], needle: &[u8]) -> bool {
    !needle.is_empty() && bytes.windows(needle.len()).any(|w| w == needle)
}

/// Which of `wanted` the index folder already names: every `local_*.json` in it is read, without following a link, within the
/// reader's bounds. A file the reader takes for an entry counts by its `cliSessionId`; any other one by the text of a wanted
/// identifier in it (an entry naming a session holds its identifier). `None` when a file could not be read within the bounds (too
/// many, too large, refused): it might name a wanted session, so nothing is written.
fn already_listed(dir: &Path, wanted: &[&str]) -> Option<HashSet<String>> {
    let mut found = HashSet::new();
    let mut budget = desktop::TOTAL_MAX;
    let mut files = 0usize;
    for item in std::fs::read_dir(dir).ok()?.flatten() {
        let name = item.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        if !(name.starts_with("local_") && name.ends_with(".json")) {
            continue;
        }
        files += 1;
        if files > desktop::FILES_MAX {
            return None;
        }
        let path = item.path();
        // A link is no file of the app's and is never followed.
        if std::fs::symlink_metadata(&path).is_ok_and(|m| m.file_type().is_symlink()) {
            continue;
        }
        let mut file = match open_regular(&path) {
            Ok(f) => f,
            // Gone since the listing: it names nothing any more.
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(_) => return None,
        };
        let cap = desktop::FILE_MAX.min(budget);
        let mut bytes = Vec::new();
        Read::by_ref(&mut file)
            .take(cap + 1)
            .read_to_end(&mut bytes)
            .ok()?;
        if bytes.len() as u64 > cap {
            return None;
        }
        budget -= bytes.len() as u64;
        match desktop::parse_session(&bytes) {
            Some(s) if wanted.contains(&s.cli_session_id.as_str()) => {
                found.insert(s.cli_session_id);
            }
            Some(_) => {}
            None => {
                for w in wanted.iter().filter(|w| holds(&bytes, w.as_bytes())) {
                    found.insert((*w).to_string());
                }
            }
        }
    }
    Some(found)
}

/// One new file of Shelltown's own in the index folder: created exclusively, owner-only, never through a link. Returns its
/// identifier (`sessionId`).
fn write_entry(dir: &Path, l: &Listing, now: u64) -> std::io::Result<String> {
    let (id, value) = entry(&l.cli, &l.cwd, &l.title, l.model.as_deref(), &l.mode, now);
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open(dir.join(format!("{id}.json")))
        .and_then(|mut f| f.write_all(value.to_string().as_bytes()))
        .map(|()| id)
}

/// Where the store keeps the identifier of the entry Shelltown wrote for a CLI session: the reader of the app's index takes that
/// entry for Shelltown's own word, not the app's (`Engine::desktop_entry_ours`).
pub(crate) fn own_entry_key(cli: &str) -> String {
    format!("desktop.own_entry.{cli}")
}

/// On a guard thread: the sessions the index folder does not name yet each get their file. Returns the CLI sessions listed
/// (found there, or written), with the identifier of the entry written for those that got one now.
fn list_in(root: &Path, wanted: &[Listing], now: u64) -> Vec<(String, Option<String>)> {
    let Some(dir) = index_dir(root) else {
        log("desktop_list.no_index", "");
        return Vec::new();
    };
    let ids: Vec<&str> = wanted.iter().map(|l| l.cli.as_str()).collect();
    let Some(known) = already_listed(&dir, &ids) else {
        log("desktop_list.index_unreadable", "");
        return Vec::new();
    };
    let mut listed = Vec::new();
    for l in wanted {
        if known.contains(&l.cli) {
            listed.push((l.cli.clone(), None));
            continue;
        }
        match write_entry(&dir, l, now) {
            Ok(id) => listed.push((l.cli.clone(), Some(id))),
            Err(e) => log("desktop_list.write", &e.to_string()),
        }
    }
    listed
}

/// The entry the app lists and resumes a session by: its own key names, the fewest of them.
pub(crate) fn entry(
    cli_session: &str,
    cwd: &str,
    title: &str,
    model: Option<&str>,
    mode: &str,
    now: u64,
) -> (String, Value) {
    let id = format!("local_{}", uuid_v4());
    let value = json!({
        "sessionId": id,
        "cliSessionId": cli_session,
        "cwd": cwd,
        "originCwd": cwd,
        "gitAnchors": [],
        "createdAt": now,
        "lastActivityAt": now,
        "lastFocusedAt": now,
        "model": model.unwrap_or(""),
        "isArchived": false,
        "title": title,
        "titleSource": "auto",
        "permissionMode": mode,
        "enabledMcpTools": {},
    });
    (id, value)
}

impl Engine {
    /// `claude.desktopListing`: on, the notch asks for the consent first; off, at once.
    pub(crate) fn h_claude_desktop_listing(
        &mut self,
        conn: ConnId,
        p: ClaudeDesktopListingParams,
    ) -> Res<ClaudeDesktopListingResult> {
        if !p.on || self.settings.engine_bool(SETTING, false) {
            if !p.on {
                self.desktop_listing_set(false);
            }
            return Ok(ClaudeDesktopListingResult::Done(
                ClaudeDesktopListingResultDone {
                    status: Default::default(),
                },
            ));
        }
        let fields = vec![DisplayField {
            path: gt("gx.desktop_list.path", &[]),
            type_: DisplayFieldType::String,
            value: format!("~/{INDEX}"),
            flagged: None,
        }];
        let status = self.start_gesture(
            conn,
            GestureKind::ManagedWrite,
            &gt("gx.desktop_list.title", &[]),
            &gt("gx.desktop_list.body", &[]),
            fields,
            false,
            GestureCtx::DesktopListing,
            None,
        )?;
        Ok(ClaudeDesktopListingResult::NeedsGesture(status))
    }

    /// The gesture confirmed: the consent is on, and the Claude Code sessions Shelltown runs now are listed at once.
    pub(crate) fn finish_desktop_listing(&mut self) -> bool {
        if !self.desktop_listing_set(true) {
            return false;
        }
        let live: Vec<Listing> = self
            .hosted_claude_cwds()
            .into_iter()
            .filter_map(|(sid, cwd)| self.desktop_listing_of(&sid, &cwd))
            .collect();
        self.desktop_list(live);
        true
    }

    fn desktop_listing_set(&mut self, on: bool) -> bool {
        let value = json!(on);
        if let Err(e) = self.store.setting_put("engine", PRINCIPAL, SETTING, &value) {
            log("store.setting_put", &e.to_string());
            return false;
        }
        self.settings
            .load(crate::settings::Scope::Engine, SETTING, value.clone());
        let mut values = Settings::new();
        values.insert(SETTING.to_string(), value);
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

    /// What the entry of a Claude Code conversation Shelltown runs says: its CLI session, its folder, its title, model and the mode
    /// Shelltown last launched it in. `None` for any other session.
    pub(crate) fn desktop_listing_of(&self, sid: &str, cwd: &Path) -> Option<Listing> {
        let e = self.sessions.get(sid).filter(|e| !e.demo)?;
        if !crate::sessions::claude_launched_here(e.session.source) {
            return None;
        }
        let cli = e
            .provider_id
            .clone()
            .or_else(|| e.session.provider.session_id.clone())?;
        let mode = self
            .store
            .meta(&crate::modes::launch_mode_key(sid))
            .ok()
            .flatten();
        Some(Listing::new(
            &cli,
            &cwd.to_string_lossy(),
            e.session.title.as_deref(),
            e.session.model.as_ref().map(|m| m.id.as_str()),
            mode.as_deref().unwrap_or("manual"),
        ))
    }

    /// Claude Code sessions Shelltown runs, added to the app's list when the person consented: each CLI session once (what the
    /// folder already names, or this run listed, is left), off the engine loop. Never fatal: a failure is logged, the sessions go
    /// on, and a later pass may list them.
    pub(crate) fn desktop_list(&mut self, wanted: Vec<Listing>) {
        if !self.settings.engine_bool(SETTING, false) || self.o.count_only {
            return;
        }
        let wanted = self.desktop_listed.claim(wanted);
        if wanted.is_empty() {
            return;
        }
        let claimed: Vec<String> = wanted.iter().map(|l| l.cli.clone()).collect();
        let back = claimed.clone();
        self.desktop_listed.next += 1;
        let root = Path::new(&self.o.home).join(INDEX);
        let place = root.clone();
        let sent = self.guard.submit(
            format!("desktop-list:{}", self.desktop_listed.next),
            &place,
            move || list_in(&root, &wanted, now_ms()),
            move |e: &mut Engine, listed| {
                let listed = listed.unwrap_or_default();
                // What was written is Shelltown's own entry from now on (`own_entry_key`).
                for (cli, id) in &listed {
                    let Some(id) = id else { continue };
                    if let Err(err) = e.store.set_meta(&own_entry_key(cli), id) {
                        log("store.set_meta", &err.to_string());
                    }
                }
                let listed: Vec<String> = listed.into_iter().map(|(cli, _)| cli).collect();
                e.desktop_listed.settle(&claimed, &listed);
            },
        );
        if sent == crate::guard::Submit::Rejected {
            log("desktop_list.busy", "");
            self.desktop_listed.settle(&back, &[]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_entry_carries_what_the_app_lists_and_resumes_by() {
        let (id, v) = entry(
            "0d4f7a3e-1111-4222-8333-444455556666",
            "/Users/ada/atlas",
            "Fix the build",
            Some("opus"),
            "default",
            42,
        );
        assert!(id.starts_with("local_") && id.len() == 42, "{id}");
        assert_eq!(id.as_bytes()[6 + 14], b'4');
        assert_eq!(v["sessionId"], id.as_str());
        assert_eq!(v["cliSessionId"], "0d4f7a3e-1111-4222-8333-444455556666");
        assert_eq!(v["cwd"], "/Users/ada/atlas");
        assert_eq!(v["isArchived"], false);
        assert_eq!(v["title"], "Fix the build");
        assert_eq!(v["createdAt"], 42);
    }

    #[test]
    fn the_index_folder_is_the_one_written_to_last_and_links_are_not_followed() {
        let root = std::env::temp_dir().join(format!("st-desk-{}", random_hex(6)));
        let old = root.join("acc1").join("org1");
        let new = root.join("acc2").join("org2");
        std::fs::create_dir_all(&old).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        std::fs::create_dir_all(&new).unwrap();
        std::os::unix::fs::symlink(&old, root.join("acc2").join("link")).unwrap();
        assert_eq!(index_dir(&root), Some(new));
        assert_eq!(index_dir(&root.join("nothing")), None);
        std::fs::remove_dir_all(&root).unwrap();
    }

    const A: &str = "0d4f7a3e-1111-4222-8333-44445555aaaa";
    const B: &str = "0d4f7a3e-1111-4222-8333-44445555bbbb";
    const C: &str = "0d4f7a3e-1111-4222-8333-44445555cccc";
    const D: &str = "0d4f7a3e-1111-4222-8333-44445555dddd";
    const E: &str = "0d4f7a3e-1111-4222-8333-44445555eeee";

    fn index() -> (PathBuf, PathBuf) {
        let root = std::env::temp_dir().join(format!("st-desk-list-{}", random_hex(6)));
        let dir = root.join("acc").join("org");
        std::fs::create_dir_all(&dir).unwrap();
        (root, dir)
    }

    fn listing(cli: &str) -> Listing {
        Listing::new(cli, "/Users/ada/atlas", Some("Fix"), None, "manual")
    }

    /// The app's entries (regular `local_*.json` files) that name `cli`.
    fn entries_for(dir: &Path, cli: &str) -> usize {
        std::fs::read_dir(dir)
            .unwrap()
            .flatten()
            .filter(|e| {
                let name = e.file_name().to_string_lossy().into_owned();
                name.starts_with("local_")
                    && e.file_type().is_ok_and(|t| t.is_file())
                    && std::fs::read(e.path())
                        .ok()
                        .and_then(|b| desktop::parse_session(&b))
                        .is_some_and(|s| s.cli_session_id == cli)
            })
            .count()
    }

    /// Issue 103: a CLI session the folder already names, by Shelltown's entry of an earlier run or by the app's own (even one the
    /// reader cannot take for an entry), is never listed twice; a link is not followed.
    #[test]
    fn what_the_index_folder_already_names_is_never_listed_again() {
        let (root, dir) = index();
        let elsewhere = root.join("outside.json");
        std::fs::write(&elsewhere, json!({"cliSessionId": C}).to_string()).unwrap();
        std::os::unix::fs::symlink(&elsewhere, dir.join("local_link.json")).unwrap();
        std::fs::write(
            dir.join("local_app.json"),
            json!({"sessionId": "local_app", "cliSessionId": B, "title": "The app's own"})
                .to_string(),
        )
        .unwrap();
        // Not JSON the reader takes, but it names D.
        std::fs::write(
            dir.join("local_odd.json"),
            format!("{{\"cliSessionId\": \"{D}\", "),
        )
        .unwrap();
        std::fs::write(
            dir.join("other.json"),
            json!({"cliSessionId": E}).to_string(),
        )
        .unwrap();
        assert!(write_entry(&dir, &listing(A), 1).is_ok());
        let found = already_listed(&dir, &[A, B, C, D, E]).unwrap();
        assert_eq!(found, [A, B, D].into_iter().map(String::from).collect());

        // A pass lists what is missing only, and a second pass writes nothing more.
        let wanted = [A, B, C, E].map(listing);
        let listed = list_in(&root, &wanted, 2);
        assert_eq!(listed.len(), 4, "{listed:?}");
        assert_eq!((entries_for(&dir, A), entries_for(&dir, B)), (1, 1));
        assert_eq!((entries_for(&dir, C), entries_for(&dir, E)), (1, 1));
        let before = std::fs::read_dir(&dir).unwrap().count();
        assert_eq!(list_in(&root, &wanted, 3).len(), 4);
        assert_eq!(
            std::fs::read_dir(&dir).unwrap().count(),
            before,
            "nothing written twice"
        );
        // The link and the app's file were left as they were.
        assert!(std::fs::symlink_metadata(dir.join("local_link.json"))
            .unwrap()
            .file_type()
            .is_symlink());
        assert_eq!(
            desktop::parse_session(&std::fs::read(&elsewhere).unwrap())
                .unwrap()
                .cli_session_id,
            C
        );
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// A folder that cannot be read within its bounds might name the session: nothing is written.
    #[test]
    fn an_index_past_its_bounds_gets_nothing_written() {
        let (root, dir) = index();
        for i in 0..=desktop::FILES_MAX {
            std::fs::write(dir.join(format!("local_{i}.json")), "{}").unwrap();
        }
        assert!(already_listed(&dir, &[A]).is_none());
        assert!(list_in(&root, &[listing(A)], 1).is_empty());
        assert_eq!(entries_for(&dir, A), 0);
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// What this run listed is never claimed again; what a pass could not list is given back for a later one.
    #[test]
    fn a_session_goes_into_one_pass_at_most_and_comes_back_only_if_it_was_not_listed() {
        let mut state = DesktopListState::default();
        let first = state.claim(vec![
            listing(A),
            listing(B),
            listing(A),
            listing("not-a-uuid"),
        ]);
        assert_eq!(first, vec![listing(A), listing(B)]);
        assert!(
            state.claim(vec![listing(A), listing(B)]).is_empty(),
            "under way or listed"
        );
        state.settle(&[A.into(), B.into()], &[A.into()]);
        assert!(state.claim(vec![listing(A)]).is_empty(), "listed this run");
        assert_eq!(
            state.claim(vec![listing(B)]),
            vec![listing(B)],
            "not listed: given back"
        );
    }
}
