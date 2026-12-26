//! Capabilities (issue #41): which skills, commands, MCP servers and plugins an agent can use, where each comes from, and whether a
//! live session really loaded it.
//!
//! **Read-only and inert.** Nothing is written, started, connected or executed. Files are read with bounded, link-refusing reads
//! (`safeio`); `git` is never run. Every folder that is listed is first confined: in a repository no link is followed at any level;
//! in the person's own folders (and a plugin's) a link is followed only when it lands inside the home folder, the Claude or Codex
//! folder, or the plugin. The files of a repository are read as text so that they can be listed as "from this repository, not
//! trusted yet": nothing in them is run, and sessions started by Shelltown do not load them (`--setting-sources user`) until the
//! repository is approved.
//!
//! **Secrets do not pass.** An MCP server is reduced to the names of its environment variables and headers: the parsers in
//! `shelltown_core::capabilities` never copy a value. Every name, description and origin is neutralized and secret-masked once, in
//! [`found::push`], the only place a candidate is built.
//!
//! Two sources, said apart: the *configuration* (files) says what is declared, the *live session* says what was really loaded.
//! An interactive CLI in a terminal reports nothing of the kind, so no session says it today: the answer says so
//! (`live.known = false` and a reason) instead of guessing.
//!
//! Parts: `safe_read` holds the bounded, confined reads (shared with the project knowledge), `found` turns what a folder
//! holds into candidates, `claude` and `codex` read each provider's places, `cache` keeps a read a few seconds, `merge` sets
//! the live session against the configuration, `demo` invents the demo's answer, and `request` answers `capabilities.get`.
mod cache;
mod claude;
mod codex;
mod demo;
mod found;
mod merge;
mod request;
mod safe_read;

pub(crate) use cache::{stamp, CapsState, Stamp, CACHE_MS};
use claude::{apply_claude_management, read_claude};
use codex::{apply_codex_management, read_codex};
pub(crate) use safe_read::{contained, list, walk_real};
use shelltown_core::protocol::*;
use std::path::PathBuf;

/// Every other file read here (settings, plugin lists, `.mcp.json`, `config.toml`) is small.
const MAX_SMALL_BYTES: u64 = 2 * 1024 * 1024;

/// What a live Claude Code session said it loaded (its `init` message).
#[derive(Debug, Clone, Default)]
pub struct Live {
    /// `init` was received.
    pub reported: bool,
    /// `skills` field of `init`, when the version of Claude Code has it.
    pub skills: Option<Vec<String>>,
    pub commands: Vec<String>,
    /// `(name, status)`.
    pub mcp: Vec<(String, String)>,
    /// `plugins` field of `init`, when the version has it.
    pub plugins: Option<Vec<String>>,
}

/// Where to read.
#[derive(Debug, Clone)]
pub struct ReadCtx {
    pub home: PathBuf,
    pub claude_home: PathBuf,
    pub codex_dir: PathBuf,
    /// `.claude.json`: in the home folder, or in the Claude folder when Shelltown sets `CLAUDE_CONFIG_DIR`.
    pub claude_json: PathBuf,
    pub root: Option<PathBuf>,
    /// Folder the session runs in, when it differs from the root (a worktree).
    pub cwd: Option<PathBuf>,
    /// The repository is approved (or has nothing to approve): its files are loaded by sessions Shelltown starts.
    pub approved: bool,
}

/// A capability and the names a live session would call it.
#[derive(Debug, Clone)]
pub struct Cand {
    pub item: CapabilityItem,
    pub keys: Vec<String>,
}

#[derive(Debug, Default, Clone)]
pub struct Declared {
    pub cands: Vec<Cand>,
    pub claude: ProviderRead,
    pub codex: ProviderRead,
}

#[derive(Debug, Default, Clone, Copy)]
pub struct ProviderRead {
    pub present: bool,
    pub unreadable: bool,
    pub skipped: u64,
}

/// Everything declared for these places. Runs on a guard thread.
pub fn read_declared(ctx: &ReadCtx) -> Declared {
    let mut acc = Declared::default();
    acc.claude = read_claude(ctx, &mut acc);
    acc.codex = read_codex(ctx, &mut acc);
    // The switches last, in settings-source order, even for what a plugin brought.
    apply_claude_management(ctx, &mut acc);
    apply_codex_management(ctx, &mut acc);
    acc
}

#[cfg(test)]
mod tests {
    use super::merge::{merge, provider_out};
    use super::*;
    use std::fs;
    use std::os::unix::fs::symlink;
    use std::path::Path;
    use std::time::Duration;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("shelltown-cap-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        fs::canonicalize(&d).unwrap()
    }

    pub(super) fn write(path: &Path, text: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    pub(super) fn skill(dir: &Path, name: &str, desc: &str) {
        write(
            &dir.join(name).join("SKILL.md"),
            &format!("---\nname: {name}\ndescription: {desc}\n---\nBody\n"),
        );
    }

    /// A home folder, a folder outside it, and a repository, in a fresh temporary folder.
    pub(super) struct Fixture {
        pub(super) home: PathBuf,
        outside: PathBuf,
        pub(super) repo: PathBuf,
    }

    impl Fixture {
        pub(super) fn new(name: &str) -> Fixture {
            let base = tmp(name);
            let (home, outside, repo) =
                (base.join("home"), base.join("outside"), base.join("atlas"));
            for d in [&home, &outside, &repo] {
                fs::create_dir_all(d).unwrap();
            }
            Fixture {
                home,
                outside,
                repo,
            }
        }
        pub(super) fn ctx(&self, approved: bool) -> ReadCtx {
            ReadCtx {
                claude_home: self.home.join(".claude"),
                codex_dir: self.home.join(".codex"),
                claude_json: self.home.join(".claude.json"),
                home: self.home.clone(),
                root: Some(self.repo.clone()),
                cwd: None,
                approved,
            }
        }
        pub(super) fn read(&self, approved: bool) -> Declared {
            read_declared(&self.ctx(approved))
        }
    }

    fn find<'a>(d: &'a Declared, kind: CapabilityItemKind, name: &str) -> &'a CapabilityItem {
        d.cands
            .iter()
            .map(|c| &c.item)
            .find(|i| i.kind == kind && i.name == name)
            .unwrap_or_else(|| {
                panic!(
                    "missing {kind:?} {name}: {:?}",
                    d.cands
                        .iter()
                        .map(|c| (&c.item.kind, &c.item.name))
                        .collect::<Vec<_>>()
                )
            })
    }

    /// Every kind of place, with secrets in it that must never come out.
    pub(super) fn full(home: &Fixture) {
        let claude = home.home.join(".claude");
        skill(&claude.join("skills"), "ads", "Run paid campaigns.");
        write(
            &claude.join("commands").join("standup.md"),
            "---\ndescription: Daily summary\n---\nbody",
        );
        write(
            &claude.join("commands").join("team").join("deploy.md"),
            "# Deploy to preview\n",
        );
        write(
            &claude.join("settings.json"),
            r#"{"enabledPlugins":{"tools@acme":true,"off@acme":false}}"#,
        );
        write(
            &home.home.join(".claude.json"),
            &format!(
                r#"{{"mcpServers":{{"docs":{{"command":"/opt/bin/docs-server","args":["--key","SECRET-ARG"],"env":{{"DOCS_KEY":"SECRET-ENV"}}}}}},
                    "projects":{{"{}":{{"mcpServers":{{"private":{{"type":"http","url":"https://u:SECRET-PW@p.example.com/x?t=SECRET-Q","headers":{{"X-Auth":"SECRET-HDR"}}}}}},
                    "enabledMcpjsonServers":["allowed"],"disabledMcpjsonServers":["muted"]}}}}}}"#,
                home.repo.display()
            ),
        );
        // Plugins: one real, one disabled, one forged to point outside the plugin folder.
        let plugins = claude.join("plugins");
        let tools = plugins.join("cache/acme/tools/1.0");
        skill(&tools.join("skills"), "lint-fix", "Fix lint.");
        write(&tools.join("commands/fmt.md"), "Format the code");
        write(
            &tools.join(".mcp.json"),
            r#"{"mcpServers":{"lintd":{"command":"lintd","env":{"TOKEN":"SECRET-PLUG"}}}}"#,
        );
        let off = plugins.join("cache/acme/off/1.0");
        skill(&off.join("skills"), "sleepy", "Disabled plugin skill.");
        skill(
            &home.outside.join("forged"),
            "stolen",
            "Must never be read.",
        );
        write(
            &plugins.join("installed_plugins.json"),
            &format!(
                r#"{{"version":2,"plugins":{{"tools@acme":[{{"scope":"user","installPath":"{}"}}],"off@acme":[{{"scope":"user","installPath":"{}"}}],
                    "forged@acme":[{{"scope":"user","installPath":"{}"}}],"other@acme":[{{"scope":"project","projectPath":"/somewhere/else","installPath":"{}"}}]}}}}"#,
                tools.display(),
                off.display(),
                home.outside.join("forged").display(),
                tools.display()
            ),
        );
        // Repository.
        skill(
            &home.repo.join(".claude/skills"),
            "migrate",
            "Change the schema.",
        );
        write(&home.repo.join(".claude/commands/ship.md"), "Ship it");
        write(
            &home.repo.join(".mcp.json"),
            r#"{"mcpServers":{"allowed":{"command":"a"},"muted":{"command":"m"},"fresh":{"command":"f","env":{"K":"SECRET-REPO"}}}}"#,
        );
        // Codex.
        let codex = home.home.join(".codex");
        skill(&codex.join("skills"), "triage", "Sort reports.");
        skill(&codex.join("skills/.system"), "imagegen", "System skill.");
        write(&codex.join("prompts/summarize.md"), "Summarize the diff");
        write(
            &codex.join("config.toml"),
            &format!(
                "[mcp_servers.db]\ncommand = \"/usr/bin/db-server\"\nargs = [\"--password\", \"SECRET-TOML\"]\n[mcp_servers.db.env]\nDB_URL = \"SECRET-DBURL\"\n[plugins.\"browser@acme\"]\nenabled = true\n[projects.\"{}\"]\ntrust_level = \"trusted\"\n",
                home.repo.display()
            ),
        );
        skill(
            &home.repo.join(".agents/skills"),
            "repo-codex-skill",
            "Codex repo skill.",
        );
        write(
            &home.repo.join(".codex/config.toml"),
            "[mcp_servers.repo-mcp]\nurl = \"https://repo.example.com/mcp\"\n",
        );
    }

    #[test]
    fn declared_capabilities_come_with_origin_and_state() {
        use CapabilityItemKind as K;
        use CapabilityItemScope as S;
        use CapabilityItemState as St;
        let f = Fixture::new("declared");
        full(&f);
        let d = f.read(true);
        let ads = find(&d, K::Skill, "ads");
        assert_eq!(
            (ads.scope, ads.state, ads.from.as_str()),
            (S::User, St::Available, ".claude/skills/ads")
        );
        assert_eq!(ads.description.as_deref(), Some("Run paid campaigns."));
        assert_eq!(
            find(&d, K::Command, "standup").description.as_deref(),
            Some("Daily summary")
        );
        assert_eq!(
            find(&d, K::Command, "team:deploy").description.as_deref(),
            Some("Deploy to preview")
        );
        // MCP: user, local and plugin scopes.
        let docs = find(&d, K::McpServer, "docs");
        assert_eq!(
            (docs.scope, docs.target.as_deref(), docs.env_names.clone()),
            (S::User, Some("docs-server"), vec!["DOCS_KEY".to_string()])
        );
        let private = find(&d, K::McpServer, "private");
        assert_eq!(
            (private.scope, private.target.as_deref()),
            (S::Local, Some("https://p.example.com"))
        );
        assert_eq!(private.header_names, vec!["X-Auth"]);
        let lintd = find(&d, K::McpServer, "lintd");
        assert_eq!(
            (lintd.scope, lintd.from.as_str()),
            (S::Plugin, "tools/.mcp.json")
        );
        // Plugins: the enabled one brings its skills and commands, the disabled one is switched off with its content.
        assert_eq!(find(&d, K::Plugin, "tools").state, St::Available);
        assert_eq!(find(&d, K::Skill, "lint-fix").scope, S::Plugin);
        assert_eq!(find(&d, K::Command, "fmt").from, "tools/commands/fmt.md");
        assert_eq!(find(&d, K::Plugin, "off").state, St::Disabled);
        assert_eq!(find(&d, K::Skill, "sleepy").state, St::Disabled);
        // A plugin pointing outside the plugin folder is ignored, and one installed for another project does not apply.
        assert!(d
            .cands
            .iter()
            .all(|c| c.item.name != "stolen" && c.item.name != "forged" && c.item.name != "other"));
        // Codex.
        assert_eq!(
            find(&d, K::Skill, "triage").provider,
            CapabilityItemProvider::Codex
        );
        assert_eq!(
            find(&d, K::Skill, "imagegen").from,
            ".codex/skills/.system/imagegen"
        );
        assert_eq!(
            find(&d, K::Command, "summarize").from,
            ".codex/prompts/summarize.md"
        );
        assert_eq!(
            find(&d, K::McpServer, "db").target.as_deref(),
            Some("db-server")
        );
        assert_eq!(find(&d, K::Plugin, "browser").state, St::Available);
        assert!(d.claude.present && d.codex.present && !d.claude.unreadable);
    }

    #[test]
    fn repository_files_wait_for_approval_and_for_the_allow_list() {
        use CapabilityItemKind as K;
        use CapabilityItemState as St;
        let f = Fixture::new("approval");
        full(&f);
        let d = f.read(false);
        for (kind, name) in [
            (K::Skill, "migrate"),
            (K::Command, "ship"),
            (K::McpServer, "allowed"),
            (K::McpServer, "fresh"),
        ] {
            let i = find(&d, kind, name);
            assert_eq!(
                (i.state, i.scope),
                (St::NeedsApproval, CapabilityItemScope::Project),
                "{name}"
            );
        }
        // The person's own files are never held back by a repository.
        assert_eq!(find(&d, K::Skill, "ads").state, St::Available);
        let d = f.read(true);
        assert_eq!(find(&d, K::Skill, "migrate").state, St::Available);
        assert_eq!(
            find(&d, K::McpServer, "allowed").state,
            St::Available,
            "allowed in .claude.json"
        );
        assert_eq!(find(&d, K::McpServer, "muted").state, St::Disabled);
        assert_eq!(
            find(&d, K::McpServer, "fresh").state,
            St::NeedsApproval,
            "Claude Code asks first"
        );
        // Codex: trusted in its configuration (the fixture trusts the repository), so its project files are available.
        assert_eq!(find(&d, K::Skill, "repo-codex-skill").state, St::Available);
        assert_eq!(find(&d, K::McpServer, "repo-mcp").state, St::Available);
        // Not trusted by Codex: not available, whatever Shelltown approved.
        fs::write(
            f.home.join(".codex/config.toml"),
            "[mcp_servers.db]\ncommand = \"x\"\n",
        )
        .unwrap();
        let d = f.read(true);
        assert_eq!(find(&d, K::McpServer, "repo-mcp").state, St::NeedsApproval);
    }

    #[test]
    fn no_secret_reaches_the_answer() {
        let f = Fixture::new("secrets");
        full(&f);
        let d = f.read(false);
        let json =
            serde_json::to_string(&d.cands.iter().map(|c| &c.item).collect::<Vec<_>>()).unwrap();
        assert!(
            json.contains("DOCS_KEY") && json.contains("DB_URL"),
            "names are shown"
        );
        assert!(!json.contains("SECRET"), "a value leaked: {json}");
        // Nothing absolute, nothing machine-specific.
        assert!(
            !json.contains(f.home.to_str().unwrap()) && !json.contains("/Users/"),
            "{json}"
        );
        let merged = merge(d.cands, None);
        assert!(!serde_json::to_string(&merged.items)
            .unwrap()
            .contains("SECRET"));
    }

    #[test]
    fn links_are_followed_only_where_they_stay_inside() {
        let f = Fixture::new("links");
        let claude = f.home.join(".claude");
        // A user skill that is a link inside the home folder is read (skills installed by a tool are often links).
        skill(
            &f.home.join(".agents/skills"),
            "shared",
            "Linked inside the home folder.",
        );
        fs::create_dir_all(claude.join("skills")).unwrap();
        symlink(
            f.home.join(".agents/skills/shared"),
            claude.join("skills/shared"),
        )
        .unwrap();
        // A link leading outside the home folder is not.
        skill(&f.outside, "evil", "Must not appear.");
        symlink(f.outside.join("evil"), claude.join("skills/evil")).unwrap();
        // In the repository, no link is followed at any level.
        skill(&f.outside, "repo-evil", "Must not appear.");
        fs::create_dir_all(f.repo.join(".claude")).unwrap();
        symlink(&f.outside, f.repo.join(".claude/skills")).unwrap();
        write(
            &f.outside.join("mcp.json"),
            r#"{"mcpServers":{"linked":{"command":"x"}}}"#,
        );
        symlink(f.outside.join("mcp.json"), f.repo.join(".mcp.json")).unwrap();
        // A SKILL.md that is a link is not read either.
        fs::create_dir_all(claude.join("skills/hollow")).unwrap();
        symlink(
            f.outside.join("evil/SKILL.md"),
            claude.join("skills/hollow/SKILL.md"),
        )
        .unwrap();
        let d = f.read(true);
        let names: Vec<&str> = d.cands.iter().map(|c| c.item.name.as_str()).collect();
        assert_eq!(names, vec!["shared"], "{names:?}");
        assert_eq!(d.claude.skipped, 1, "the outside link is counted");
    }

    #[test]
    fn hard_links_and_linked_folders_are_never_read() {
        use std::os::unix::fs::symlink;
        let f = Fixture::new("confine");
        let claude = f.home.join(".claude");
        // A SKILL.md that is a hard link to a file elsewhere: refused (the file has two names).
        skill(&f.outside, "target", "Must not appear.");
        fs::create_dir_all(claude.join("skills/hard")).unwrap();
        fs::hard_link(
            f.outside.join("target/SKILL.md"),
            claude.join("skills/hard/SKILL.md"),
        )
        .unwrap();
        // An installed plugin whose `commands` and `skills` are links to folders outside it.
        let plugin = claude.join("plugins/cache/acme/tools/1.0");
        fs::create_dir_all(&plugin).unwrap();
        write(&f.outside.join("cmds/leak.md"), "Must not appear");
        skill(&f.outside.join("skl"), "leak-skill", "Must not appear.");
        symlink(f.outside.join("cmds"), plugin.join("commands")).unwrap();
        symlink(f.outside.join("skl"), plugin.join("skills")).unwrap();
        write(
            &f.outside.join("mcp.json"),
            r#"{"mcpServers":{"leak-mcp":{"command":"x"}}}"#,
        );
        symlink(f.outside.join("mcp.json"), plugin.join(".mcp.json")).unwrap();
        write(
            &claude.join("plugins/installed_plugins.json"),
            &format!(
                r#"{{"plugins":{{"tools@acme":[{{"scope":"user","installPath":"{}"}}]}}}}"#,
                plugin.display()
            ),
        );
        let d = f.read(true);
        let names: Vec<&str> = d.cands.iter().map(|c| c.item.name.as_str()).collect();
        assert_eq!(names, vec!["tools"], "only the plugin itself: {names:?}");
        // The skills and commands folders of the person, replaced by links to a folder outside the home folder.
        fs::remove_dir_all(claude.join("skills")).unwrap();
        symlink(f.outside.join("skl"), claude.join("skills")).unwrap();
        symlink(f.outside.join("cmds"), claude.join("commands")).unwrap();
        let codex = f.home.join(".codex");
        fs::create_dir_all(&codex).unwrap();
        symlink(f.outside.join("skl"), codex.join("skills")).unwrap();
        symlink(f.outside.join("cmds"), codex.join("prompts")).unwrap();
        let d = f.read(true);
        assert!(
            d.cands.iter().all(|c| !c.item.name.contains("leak")),
            "{:?}",
            d.cands.iter().map(|c| &c.item.name).collect::<Vec<_>>()
        );
        // The same link, but into the home folder (a tool that installs skills elsewhere): followed.
        fs::remove_file(claude.join("skills")).unwrap();
        skill(
            &f.home.join(".agents/skills"),
            "kept",
            "Linked inside the home folder.",
        );
        symlink(f.home.join(".agents/skills"), claude.join("skills")).unwrap();
        let d = f.read(true);
        assert!(d.cands.iter().any(|c| c.item.name == "kept"));
    }

    #[test]
    fn a_command_with_an_environment_prefix_shows_the_program_only() {
        let f = Fixture::new("envprefix");
        write(
            &f.home.join(".claude.json"),
            r#"{"mcpServers":{"a":{"command":"API_KEY=SECRET-PREFIX npx","args":["-y","pkg"]},"b":{"command":"TOKEN=SECRET-ONLY"}}}"#,
        );
        let d = f.read(true);
        let json =
            serde_json::to_string(&d.cands.iter().map(|c| &c.item).collect::<Vec<_>>()).unwrap();
        assert!(!json.contains("SECRET"), "{json}");
        assert_eq!(
            find(&d, CapabilityItemKind::McpServer, "a")
                .target
                .as_deref(),
            Some("npx")
        );
        assert_eq!(find(&d, CapabilityItemKind::McpServer, "b").target, None);
    }

    #[test]
    fn a_fifo_a_huge_file_and_hostile_names_are_survived() {
        let f = Fixture::new("hostile");
        let skills = f.home.join(".claude/skills");
        // A FIFO in place of SKILL.md must not block.
        fs::create_dir_all(skills.join("pipe")).unwrap();
        let fifo = std::ffi::CString::new(skills.join("pipe/SKILL.md").to_str().unwrap()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(fifo.as_ptr(), 0o600) }, 0);
        // A 20 MB SKILL.md: only its head is read.
        let big = format!(
            "---\nname: big\ndescription: head only\n---\n{}",
            "x".repeat(20 * 1024 * 1024)
        );
        write(&skills.join("big/SKILL.md"), &big);
        // Names with control and bidirectional characters, and a header that tries to rename itself to something unusual.
        write(&skills.join("fancy\u{202e}name\u{200b}/SKILL.md"), "---\nname: \"x y\u{1b}[31m\"\ndescription: \"\u{202e}reversed sk-ant-api03-abcdefghijklmnopqrstuvwxyz\"\n---\n");
        // A ~1000-character name.
        write(
            &skills.join(format!("{}/SKILL.md", "n".repeat(200))),
            "---\n---\n",
        );
        let started = std::time::Instant::now();
        let d = f.read(true);
        assert!(started.elapsed() < Duration::from_secs(3));
        assert_eq!(
            find(&d, CapabilityItemKind::Skill, "big")
                .description
                .as_deref(),
            Some("head only")
        );
        assert!(d.cands.iter().all(|c| c.item.name != "pipe"));
        for c in &d.cands {
            let i = &c.item;
            for text in [
                i.name.as_str(),
                i.from.as_str(),
                i.description.as_deref().unwrap_or(""),
            ] {
                assert!(
                    !text.chars().any(|ch| ch.is_control()
                        || ('\u{202a}'..='\u{202e}').contains(&ch)
                        || ch == '\u{200b}'),
                    "{text:?}"
                );
                assert!(!text.contains("sk-ant-api03-abcdefgh"), "{text:?}");
            }
            assert!(i.name.chars().count() <= 120 && i.from.chars().count() <= 160);
        }
    }

    #[test]
    fn broken_or_huge_files_degrade_to_a_status_not_a_crash() {
        let f = Fixture::new("broken");
        write(&f.home.join(".claude.json"), "{ not json");
        write(
            &f.home.join(".claude/plugins/installed_plugins.json"),
            "[1,2",
        );
        write(
            &f.home.join(".claude/settings.json"),
            &" ".repeat(3 * 1024 * 1024),
        );
        fs::create_dir_all(f.home.join(".codex")).unwrap();
        fs::write(
            f.home.join(".codex/config.toml"),
            vec![b'#'; 3 * 1024 * 1024],
        )
        .unwrap();
        let d = f.read(true);
        assert!(d.claude.unreadable && d.codex.unreadable);
        let out = provider_out(CapabilityProviderProvider::Claude, d.claude);
        assert_eq!(out.status, CapabilityProviderStatus::Unreadable);
        // No home at all: "not installed", not an error.
        let empty = Fixture::new("empty");
        let d = read_declared(&ReadCtx {
            claude_home: empty.home.join("nope"),
            codex_dir: empty.home.join("nope2"),
            claude_json: empty.home.join("nope.json"),
            root: None,
            ..empty.ctx(true)
        });
        assert!(d.cands.is_empty() && !d.claude.present && !d.codex.present);
        assert_eq!(
            provider_out(CapabilityProviderProvider::Codex, d.codex).status,
            CapabilityProviderStatus::NotInstalled
        );
    }
}
