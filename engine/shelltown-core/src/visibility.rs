//! Which local sessions Shelltown shows: those Claude Desktop also shows, plus those of the terminal and those
//! this instance drives (decision 0016). Pure function: no disk, no clock, everything comes from the arguments.
use crate::desktop::DesktopIndex;
use std::path::Path;

/// Why a session is hidden.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    /// Launched by Claude Desktop, absent from its index: deleted in Desktop.
    DeletedInDesktop,
    /// Launched by another Shelltown instance (test build, bench): its `discussions` or `worktrees` folder.
    OtherInstance,
    /// `sdk-cli` in a temporary folder: test bench or script.
    TempSdk,
    /// Nothing of the session exists any more: an SDK session with neither a transcript nor a Desktop index entry, or a
    /// session in a temporary folder whose transcript was deleted (a trial cleaned up after itself).
    Vanished,
    /// Launched in a terminal (`entrypoint` `cli`), and Settings does not show them.
    Terminal,
}

/// Settings choices (issue #29, decision 0019). The default values are the rule of decision 0016.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Prefs {
    /// Follow Claude Desktop: a session deleted in Desktop is hidden, and Desktop's archiving and title apply.
    pub follow_desktop: bool,
    /// Show sessions launched in a terminal.
    pub terminal: bool,
    /// Show those of another Shelltown instance (test build, bench).
    pub other_instance: bool,
    /// Show those launched by a script in a temporary folder.
    pub temp_scripts: bool,
}

impl Default for Prefs {
    fn default() -> Prefs {
        Prefs {
            follow_desktop: true,
            terminal: true,
            other_instance: false,
            temp_scripts: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Show,
    Hide(Why),
}

/// What we know about a local session.
#[derive(Debug, Clone, Copy, Default)]
pub struct Candidate<'a> {
    /// `entrypoint` field of the transcript or of the session file.
    pub entrypoint: Option<&'a str>,
    /// `provider.entry` of the session (`sdk`, `print`, `interactive`…), when the exact `entrypoint` is missing.
    pub entry_kind: Option<&'a str>,
    pub cwd: Option<&'a str>,
    /// The transcript no longer exists on disk: absent from a listing of the disk made after it was last read.
    pub transcript_missing: bool,
    /// Launched by this instance (source `claude-spawned`, or a folder under its data folder).
    pub driven_here: bool,
}

pub const DESKTOP_ENTRYPOINT: &str = "claude-desktop";

fn components(path: &str) -> Option<Vec<&str>> {
    if !path.starts_with('/') || path.contains('\0') {
        return None;
    }
    let mut out = Vec::new();
    for part in path.split('/').filter(|p| !p.is_empty()) {
        if part == ".." {
            return None;
        }
        if part != "." {
            out.push(part);
        }
    }
    Some(out)
}

/// `/private/var/folders/xx/yyyy/T/…`, `/var/folders/xx/yyyy/T/…`, `/private/tmp/…`, `/tmp/…`.
pub fn is_temp_dir(cwd: &str) -> bool {
    let Some(c) = components(cwd) else {
        return false;
    };
    matches!(
        c.as_slice(),
        ["private", "tmp", _, ..]
            | ["tmp", _, ..]
            | ["private", "var", "folders", _, _, "T", _, ..]
            | ["var", "folders", _, _, "T", _, ..]
    )
}

/// Under the `discussions` or `worktrees` folder of a Shelltown data folder (`Application Support/Shelltown…`) that
/// is not this instance's. A repository named `shelltown` is not one.
pub fn is_other_instance_dir(cwd: &str, own_data_dir: &Path) -> bool {
    let Some(c) = components(cwd) else {
        return false;
    };
    if Path::new(cwd).starts_with(own_data_dir) {
        return false;
    }
    c.windows(3).any(|w| {
        w[0] == "Application Support"
            && is_shelltown_data_name(w[1])
            && matches!(w[2], "discussions" | "worktrees")
    })
}

/// The name of a Shelltown data folder under `Application Support` (the product's, the test build's, a bench's).
fn is_shelltown_data_name(name: &str) -> bool {
    name.to_ascii_lowercase().starts_with("shelltown")
}

/// A folder an application keeps for itself, never one of the person's projects: this instance's data folder (its
/// discussions, worktrees), any Shelltown data folder (`Application Support/Shelltown…`), or Claude Desktop's
/// (`Application Support/Claude`, where its scratch workspaces live). `~/.claude` is not one: people work there (skills).
pub fn is_app_data_dir(path: &str, own_data_dir: &Path) -> bool {
    let Some(c) = components(path) else {
        return false;
    };
    is_under(path, own_data_dir)
        || c.windows(2).any(|w| {
            w[0] == "Application Support" && (w[1] == "Claude" || is_shelltown_data_name(w[1]))
        })
}

/// The folder Claude Desktop gives a conversation started without one (`…/Application Support/Claude/scratch-workspaces/…`): no
/// project, like Shelltown's own discussions. Its name (`scratch-2026-11-11-5cfc63`) is the app's, never a project's.
pub fn is_desktop_scratch(path: &str) -> bool {
    // Read at each status a CLI writes: the folder's name first, without splitting the path.
    path.contains("/scratch-workspaces/")
        && components(path).is_some_and(|c| {
            c.windows(3).any(|w| {
                w[0] == "Application Support" && w[1] == "Claude" && w[2] == "scratch-workspaces"
            })
        })
}

/// A temporary location (`/tmp/…`, `/private/tmp/…`, `/var/folders/…/T/…`, which is where `$TMPDIR` points), outside the
/// person's home folder: a home folder is never temporary.
pub fn is_temp_location(path: &str, home: &Path) -> bool {
    is_temp_dir(path) && !Path::new(path).starts_with(home)
}

/// Launched by this instance: source `claude-spawned`, or a folder under its data folder.
pub fn driven_here(spawned: bool, cwd: Option<&str>, own_data_dir: &Path) -> bool {
    spawned || cwd.is_some_and(|c| is_under(c, own_data_dir))
}

/// Is the path under this instance's data folder?
pub fn is_under(cwd: &str, dir: &Path) -> bool {
    components(cwd).is_some() && Path::new(cwd).starts_with(dir)
}

/// Decides for the session whose transcript is `cli_id`. The Desktop index is read only once, by the caller.
pub fn decide(
    c: &Candidate,
    cli_id: &str,
    desktop: &DesktopIndex,
    own_data_dir: &Path,
    prefs: &Prefs,
) -> Verdict {
    if c.driven_here {
        return Verdict::Show;
    }
    // Known to Desktop: it follows Desktop, wherever it was launched.
    if desktop.get(cli_id).is_some() {
        return Verdict::Show;
    }
    if prefs.follow_desktop && c.entrypoint == Some(DESKTOP_ENTRYPOINT) && desktop.is_complete() {
        return Verdict::Hide(Why::DeletedInDesktop);
    }
    if !prefs.terminal && c.entrypoint == Some("cli") {
        return Verdict::Hide(Why::Terminal);
    }
    if let Some(cwd) = c.cwd {
        if !prefs.other_instance && is_other_instance_dir(cwd, own_data_dir) {
            return Verdict::Hide(Why::OtherInstance);
        }
        if !prefs.temp_scripts && c.entrypoint == Some("sdk-cli") && is_temp_dir(cwd) {
            return Verdict::Hide(Why::TempSdk);
        }
        // A conversation in a temporary folder whose transcript was deleted: a trial that cleaned up after itself. Nothing can
        // resume it, and whatever started it (a terminal, a test build) is not one of the person's projects.
        if !prefs.temp_scripts && c.transcript_missing && is_temp_dir(cwd) {
            return Verdict::Hide(Why::Vanished);
        }
    }
    // Nothing of the session was read and its transcript no longer exists: a bench trace, which Desktop did not show.
    if c.entrypoint.is_none()
        && c.transcript_missing
        && desktop.is_complete()
        && matches!(c.entry_kind, Some("sdk" | "print"))
    {
        return Verdict::Hide(Why::Vanished);
    }
    Verdict::Show
}

/// The same rule for a Codex thread (issue #30): the thread of another Shelltown instance (test build, bench) and a `codex exec`
/// launched by a script in a temporary folder are not shown. Everything else is, whatever its origin.
pub fn decide_codex(
    cwd: Option<&str>,
    originator: Option<&str>,
    own_data_dir: &Path,
    prefs: &Prefs,
) -> Verdict {
    let Some(cwd) = cwd else {
        return Verdict::Show;
    };
    if is_under(cwd, own_data_dir) {
        return Verdict::Show;
    }
    if !prefs.other_instance && is_other_instance_dir(cwd, own_data_dir) {
        return Verdict::Hide(Why::OtherInstance);
    }
    if !prefs.temp_scripts && originator == Some("codex_exec") && is_temp_dir(cwd) {
        return Verdict::Hide(Why::TempSdk);
    }
    Verdict::Show
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: &str = "11111111-2222-4333-8444-555555555555";
    const OWN: &str = "/Users/x/Library/Application Support/Shelltown";

    #[test]
    fn a_claude_desktop_scratch_folder_is_no_project() {
        assert!(is_desktop_scratch(
            "/Users/x/Library/Application Support/Claude/scratch-workspaces/31f0/9820/scratch-2026-11-11-5cfc63"
        ));
        assert!(!is_desktop_scratch(
            "/Users/x/Library/Application Support/Claude"
        ));
        assert!(!is_desktop_scratch("/Users/x/dev/scratch-workspaces/app"));
        assert!(!is_desktop_scratch(
            "/Users/x/Library/Application Support/Claude/scratch-workspaces/../../../dev/app"
        ));
    }

    fn index(archived: bool) -> DesktopIndex {
        let f = format!(r#"{{"cliSessionId":"{A}","isArchived":{archived},"title":"t"}}"#);
        DesktopIndex::build(&[("local_a.json".into(), Some(f.into_bytes()))], None)
    }

    fn cand<'a>(entrypoint: Option<&'a str>, cwd: &'a str) -> Candidate<'a> {
        Candidate {
            entrypoint,
            cwd: Some(cwd),
            ..Candidate::default()
        }
    }

    fn d(c: &Candidate, id: &str, i: &DesktopIndex) -> Verdict {
        decide(c, id, i, Path::new(OWN), &Prefs::default())
    }

    #[test]
    fn desktop_sessions_follow_the_index() {
        let i = index(false);
        let other = "22222222-2222-4333-8444-555555555555";
        let c = cand(Some("claude-desktop"), "/Users/x/p");
        assert_eq!(d(&c, A, &i), Verdict::Show);
        assert_eq!(d(&c, other, &i), Verdict::Hide(Why::DeletedInDesktop));
    }

    #[test]
    fn missing_or_unreadable_index_changes_nothing() {
        let c = cand(Some("claude-desktop"), "/Users/x/p");
        assert_eq!(d(&c, A, &DesktopIndex::default()), Verdict::Show);
        let broken = DesktopIndex::build(&[("local_z.json".into(), Some(b"{".to_vec()))], None);
        assert_eq!(d(&c, A, &broken), Verdict::Show);
        let partial = DesktopIndex::build(
            &[
                (
                    "local_a.json".into(),
                    Some(format!(r#"{{"cliSessionId":"{A}"}}"#).into_bytes()),
                ),
                ("local_b.json".into(), None),
            ],
            None,
        );
        assert_eq!(
            d(&c, "22222222-2222-4333-8444-555555555555", &partial),
            Verdict::Show
        );
    }

    #[test]
    fn other_instance_folders_are_hidden_but_not_our_own() {
        let i = index(false);
        let theirs = "/Users/x/Library/Application Support/Shelltown-test/discussions/abc";
        assert_eq!(
            d(&cand(Some("sdk-cli"), theirs), "z", &i),
            Verdict::Hide(Why::OtherInstance)
        );
        let wt = "/Users/x/Library/Application Support/Shelltown-bench/worktrees/m1/p";
        // The user's repository is named `shelltown`: it is not a data folder.
        assert_eq!(
            d(
                &cand(Some("cli"), "/Users/x/Dev/shelltown/worktrees/feat"),
                "z",
                &i
            ),
            Verdict::Show
        );
        assert_eq!(
            d(&cand(None, wt), "z", &i),
            Verdict::Hide(Why::OtherInstance)
        );
        let own = format!("{OWN}/discussions/abc");
        assert_eq!(d(&cand(Some("sdk-cli"), &own), "z", &i), Verdict::Show);
        // A user folder named "discussions" is not an instance.
        assert_eq!(
            d(&cand(Some("cli"), "/Users/x/Dev/discussions/p"), "z", &i),
            Verdict::Show
        );
        assert!(!is_other_instance_dir(
            "/a/../Shelltown/discussions/x",
            Path::new(OWN)
        ));
    }

    #[test]
    fn sdk_cli_in_temp_dirs_is_hidden_unless_driven_here() {
        let i = index(false);
        for cwd in [
            "/private/var/folders/1r/abcd/T/tmp.X",
            "/var/folders/1r/abcd/T/shelltown-s4.q",
            "/private/tmp/claude-501/real-try.U",
            "/tmp/p0",
        ] {
            assert_eq!(
                d(&cand(Some("sdk-cli"), cwd), "z", &i),
                Verdict::Hide(Why::TempSdk),
                "{cwd}"
            );
            assert_eq!(
                d(&cand(Some("cli"), cwd), "z", &i),
                Verdict::Show,
                "terminal : {cwd}"
            );
            let mut driven = cand(Some("sdk-cli"), cwd);
            driven.driven_here = true;
            assert_eq!(d(&driven, "z", &i), Verdict::Show);
        }
        assert_eq!(
            d(&cand(Some("sdk-cli"), "/Users/x/Dev/atlas"), "z", &i),
            Verdict::Show
        );
        assert!(!is_temp_dir("/private/tmp"));
        assert!(!is_temp_dir("/private/var/folders/1r/abcd/C/x"));
        assert!(!is_temp_dir("/tmp/../Users/x"));
        assert!(!is_temp_dir("relatif/tmp/x"));
    }

    #[test]
    fn terminal_sessions_stay() {
        let i = index(false);
        assert_eq!(d(&cand(Some("cli"), "/Users/x"), "z", &i), Verdict::Show);
    }

    #[test]
    fn vanished_sdk_traces_are_hidden_only_with_a_complete_index() {
        let i = index(false);
        let c = Candidate {
            entry_kind: Some("sdk"),
            transcript_missing: true,
            ..Candidate::default()
        };
        assert_eq!(d(&c, "z", &i), Verdict::Hide(Why::Vanished));
        assert_eq!(d(&c, "z", &DesktopIndex::default()), Verdict::Show);
        let terminal = Candidate {
            entry_kind: Some("interactive"),
            transcript_missing: true,
            ..Candidate::default()
        };
        assert_eq!(d(&terminal, "z", &i), Verdict::Show);
    }

    #[test]
    fn a_trial_in_a_temporary_folder_leaves_with_its_transcript() {
        let i = index(false);
        for cwd in [
            "/private/var/folders/1r/abcd/T/tmp.trial/proj",
            "/private/tmp/claude-501/real-try.U",
        ] {
            let mut gone = cand(Some("cli"), cwd);
            gone.transcript_missing = true;
            assert_eq!(d(&gone, "z", &i), Verdict::Hide(Why::Vanished), "{cwd}");
            // Whatever Desktop's index says about the rest.
            assert_eq!(
                d(&gone, "z", &DesktopIndex::default()),
                Verdict::Hide(Why::Vanished)
            );
            // Its transcript is still there: a conversation someone runs in a temporary folder stays.
            assert_eq!(d(&cand(Some("cli"), cwd), "z", &i), Verdict::Show);
            // Driven here, or known to Desktop: it is shown, as before.
            let mut driven = gone;
            driven.driven_here = true;
            assert_eq!(d(&driven, "z", &i), Verdict::Show);
            assert_eq!(d(&gone, A, &i), Verdict::Show);
        }
        // A project's transcript cleaned up by Claude Code: the conversation stays in Shelltown.
        let mut project = cand(Some("cli"), "/Users/x/Dev/atlas");
        project.transcript_missing = true;
        assert_eq!(d(&project, "z", &i), Verdict::Show);
        // Settings › Scripts in a temporary folder shows them, as it shows the other temporary sessions.
        let mut gone = cand(Some("cli"), "/private/tmp/bench");
        gone.transcript_missing = true;
        let shown = Prefs {
            temp_scripts: true,
            ..Prefs::default()
        };
        assert_eq!(
            decide(&gone, "z", &i, Path::new(OWN), &shown),
            Verdict::Show
        );
    }

    #[test]
    fn codex_threads_follow_the_same_visibility_rules() {
        let own = Path::new(OWN);
        let show = |cwd, orig| decide_codex(cwd, orig, own, &Prefs::default()) == Verdict::Show;
        assert!(show(
            Some("/Users/x/Documents/Codex/2026-11-08/cec"),
            Some("Codex Desktop")
        ));
        assert!(show(None, None));
        assert!(show(Some("/var/tmp/shelltown-codex-a"), Some("codex_exec")));
        assert!(show(Some("/private/tmp/projet"), Some("codex-tui")));
        assert!(!show(Some("/private/tmp/bench"), Some("codex_exec")));
        assert!(!show(
            Some("/private/var/folders/ab/cdef/T/bench"),
            Some("codex_exec")
        ));
        assert!(!show(
            Some("/Users/x/Library/Application Support/Shelltown-test/discussions/abc"),
            Some("shelltown")
        ));
        assert!(show(
            Some("/Users/x/Library/Application Support/Shelltown/discussions/abc"),
            Some("shelltown")
        ));
    }

    #[test]
    fn the_settings_change_only_what_they_name() {
        let i = index(false);
        let none = DesktopIndex::build(&[], None);
        let off = |f: fn(&mut Prefs)| {
            let mut p = Prefs::default();
            f(&mut p);
            p
        };
        let dec =
            |c: &Candidate, p: &Prefs, idx: &DesktopIndex| decide(c, "z", idx, Path::new(OWN), p);
        // Follow Desktop: switched off, a session deleted in Desktop stays shown.
        let gone = cand(Some("claude-desktop"), "/Users/x/p");
        assert_eq!(
            dec(&gone, &Prefs::default(), &i),
            Verdict::Hide(Why::DeletedInDesktop)
        );
        assert_eq!(
            dec(&gone, &off(|p| p.follow_desktop = false), &i),
            Verdict::Show
        );
        // Terminal: switched off, `cli` is hidden; a Desktop session is not.
        let term = cand(Some("cli"), "/Users/x/p");
        assert_eq!(dec(&term, &Prefs::default(), &none), Verdict::Show);
        assert_eq!(
            dec(&term, &off(|p| p.terminal = false), &none),
            Verdict::Hide(Why::Terminal)
        );
        assert_eq!(
            dec(&gone, &off(|p| p.terminal = false), &none),
            Verdict::Show
        );
        // Other instance and temporary scripts: switched on, they are shown.
        let other = cand(
            Some("cli"),
            "/Users/x/Library/Application Support/Shelltown-test/discussions/a",
        );
        assert_eq!(
            dec(&other, &Prefs::default(), &none),
            Verdict::Hide(Why::OtherInstance)
        );
        assert_eq!(
            dec(&other, &off(|p| p.other_instance = true), &none),
            Verdict::Show
        );
        let script = cand(Some("sdk-cli"), "/private/tmp/bench");
        assert_eq!(
            dec(&script, &Prefs::default(), &none),
            Verdict::Hide(Why::TempSdk)
        );
        assert_eq!(
            dec(&script, &off(|p| p.temp_scripts = true), &none),
            Verdict::Show
        );
        let own = Path::new(OWN);
        let cx = |p: &Prefs| decide_codex(Some("/private/tmp/bench"), Some("codex_exec"), own, p);
        assert_eq!(cx(&Prefs::default()), Verdict::Hide(Why::TempSdk));
        assert_eq!(cx(&off(|p| p.temp_scripts = true)), Verdict::Show);
    }

    #[test]
    fn folders_kept_by_an_application_or_temporary_are_not_the_persons_projects() {
        let own = Path::new(OWN);
        for path in [
            "/Users/x/Library/Application Support/Shelltown/worktrees/m1/atlas",
            "/Users/x/Library/Application Support/Shelltown-test/discussions/abc",
            "/Users/x/Library/Application Support/Claude/scratch-workspaces/a/b/scratch-2026-11-10-79fcf3",
        ] {
            assert!(is_app_data_dir(path, own), "{path}");
        }
        assert!(is_app_data_dir(
            "/srv/data/app/tasks/t1",
            Path::new("/srv/data/app")
        ));
        for path in [
            "/Users/x/Dev/shelltown",
            "/Users/x/Dev/shelltown/.claude/worktrees/feat",
            "/Users/x/.claude/skills/mine",
            "/Users/x/Documents/Claude",
            "/Users/x/Library/Application Support/Claudette/p",
            "/Users/x/a/../Library/Application Support/Claude/p",
        ] {
            assert!(!is_app_data_dir(path, own), "{path}");
        }
        let home = Path::new("/Users/x");
        for path in [
            "/tmp/p0",
            "/private/tmp/claude-501/bench-claude",
            "/private/var/folders/1r/abcd/T/t16-idle/proj",
            "/var/folders/1r/abcd/T/real-try.U",
        ] {
            assert!(is_temp_location(path, home), "{path}");
        }
        assert!(!is_temp_location("/Users/x/Dev/tmp/p", home));
        assert!(!is_temp_location("/tmp", home));
        // A home folder under a temporary location (a test bench) is never temporary itself.
        let bench_home = Path::new("/private/tmp/bench/home");
        assert!(!is_temp_location(
            "/private/tmp/bench/home/Dev/atlas",
            bench_home
        ));
        assert!(is_temp_location(
            "/private/tmp/bench/code/atlas",
            bench_home
        ));
    }
}
