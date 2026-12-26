//! Project knowledge (issue #43): what every session of a project shares.
//!
//! Two halves, kept apart on purpose.
//!
//! * **Instruction files the agents read on their own** (CLAUDE.md, `.claude/CLAUDE.md`, CLAUDE.local.md, rules, AGENTS.md, what they
//!   import with `@`, the person's own `~/.claude/CLAUDE.md` and `~/.codex/AGENTS.md`). Listed with where each comes from, who reads
//!   it and whether sessions Shelltown starts will, and shown as inert text. **Read-only, always**: nothing is written, run or sent.
//!   Files are read with bounded, link-refusing reads (`safeio`); in a repository no link is followed at any level; `git` is never
//!   run. An import that leaves the project is listed as `outside` and never read.
//! * **Items the person adds in Shelltown** (instructions and reference documents), kept in the engine database, never in the
//!   repository. New sessions of the project receive them: Claude Code through `--append-system-prompt-file` (a file in Shelltown's
//!   own data folder, 0600); Codex, once the person turned it on, through a profile (`~/.codex/shelltown-<id>.config.toml`, written
//!   only on a native confirmation, like every file of the person's) that `codex -p <name>` layers over their configuration. The
//!   notes never go on a command line. Subscription use only: nothing here touches an
//!   API key. The version a session received is kept with the session (`sessions.knowledge_rev`) so the panel can say which
//!   conversations have which version.
//!
//! A repository's own files are never copied into what a session receives: only the person's items are. So an unapproved
//! repository can neither add to a session's instructions through Shelltown nor be read as anything but text.
//!
//! Parts: `files` lists and previews the instruction files (a short cache in front of the walker), `requests` answers the
//! panel, `codex_profile` keeps the Codex profile, `delivery` gives a new session the notes, and `demo` invents a project for
//! demo mode.
mod codex_profile;
mod delivery;
mod demo;
mod files;
mod requests;

use codex_profile::ProfileCopy;
pub(crate) use delivery::prune_context_files;
use files::CacheEntry;
use shelltown_core::knowledge::Doc;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

/// What the engine remembers between two requests.
#[derive(Default)]
pub struct KnowledgeState {
    /// The demo's items, in memory for the length of the demo (the database is never touched by a demo).
    demo: HashMap<String, Doc>,
    /// The demo's conversations and the version each holds: plain fixtures, so every status can be seen.
    demo_revs: HashMap<String, u64>,
    /// The last read of the instruction files, kept a few seconds: the panel asks on every opening and for every preview.
    cache: Arc<Mutex<Option<CacheEntry>>>,
    /// The context file written for a project at a version: written once per version, not at every launch.
    context: HashMap<String, (u64, PathBuf)>,
    /// The demo's Codex profile, in memory (`None`: off). Absent until first asked: then a fixture with an older copy.
    demo_profile: HashMap<String, Option<ProfileCopy>>,
}

/// What a new or resumed session of one agent receives from the project's notes.
pub(crate) struct Delivered {
    /// The version of the notes it comes from.
    pub rev: u64,
    /// Claude Code: the context file `--append-system-prompt-file` points at, and whether this launch created it.
    pub file: Option<(PathBuf, bool)>,
    /// Codex: the profile `-p` names.
    pub profile: Option<String>,
}

impl KnowledgeState {
    /// The demo stopped: its notes and versions go with it.
    pub(crate) fn forget_demo(&mut self) {
        self.demo.clear();
        self.demo_revs.clear();
        self.demo_profile.clear();
    }
}
