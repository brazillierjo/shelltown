//! The instruction files the agents read on their own: found by a walker that follows no link in a repository and stays in
//! the person's own folders, previewed as inert, bounded text, and kept a few seconds in a short cache. Read-only.
use crate::capabilities::{contained, list, stamp, walk_real, Stamp, CACHE_MS};
use crate::util::now_ms;
use shelltown_core::knowledge::{
    clean_preview, clip_bytes, extract_imports, file_id, IMPORT_SCAN_BYTES, MAX_FILE_BYTES,
    MAX_IMPORT_DEPTH, PREVIEW_BYTES,
};
use shelltown_core::memory::clean_line;
use shelltown_core::protocol::*;
use shelltown_core::safeio::{open_regular_single, read_head, SEVERAL_NAMES};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Component, Path, PathBuf};
use std::sync::Mutex;

/// Files in one answer.
const MAX_FILES: usize = 120;
/// Folders looked at when searching a project for nested instruction files.
const MAX_NESTED_DIRS: usize = 300;
/// How deep below the root nested instruction files are searched.
const MAX_NESTED_DEPTH: usize = 3;
/// Nested instruction files listed.
const MAX_NESTED_FILES: usize = 40;

/// Names of folders never searched for nested instruction files: dependencies and build outputs.
const SKIPPED_DIRS: [&str; 9] = [
    "node_modules",
    "target",
    "dist",
    "build",
    "vendor",
    "Pods",
    "DerivedData",
    "__pycache__",
    "venv",
];

/// Where to read.
#[derive(Debug, Clone)]
pub(super) struct ReadCtx {
    pub(super) home: PathBuf,
    pub(super) claude_home: PathBuf,
    pub(super) codex_dir: PathBuf,
    pub(super) root: Option<PathBuf>,
    /// Sessions Shelltown starts read the repository's files (approved, or nothing to approve).
    pub(super) approved: bool,
}

/// An instruction file as the walker saw it.
#[derive(Debug, Clone)]
pub(super) struct Rec {
    pub(super) name: String,
    kind: KnowledgeFileKind,
    agents: Vec<KnowledgeFileAgents>,
    scope: KnowledgeFileScope,
    pub(super) from: String,
    pub(super) imported_by: Option<String>,
    pub(super) state: KnowledgeFileState,
    pub(super) bytes: Option<u64>,
    pub(super) modified: Option<u64>,
    /// Where to read it again for the preview. Never leaves the engine.
    path: Option<PathBuf>,
    /// Where it sits, links not resolved: imports are relative to this. Never leaves the engine.
    logical: PathBuf,
    /// The demo's invented files have no path and can still be shown.
    pub(super) invented: bool,
    /// One of the person's own files, or reached from one: decides how its own imports are confined.
    user: bool,
}

impl Rec {
    /// Where the preview reads it, for the guard's domain (`None`: nothing to read).
    pub(super) fn read_path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    /// A file with nothing read yet; its name is the last segment of `from`.
    pub(super) fn new(
        scope: KnowledgeFileScope,
        kind: KnowledgeFileKind,
        agents: &[KnowledgeFileAgents],
        from: String,
        state: KnowledgeFileState,
    ) -> Rec {
        Rec {
            name: clean_line(from.rsplit('/').next().unwrap_or(""), 120),
            kind,
            agents: agents.to_vec(),
            scope,
            from,
            imported_by: None,
            state,
            bytes: None,
            modified: None,
            path: None,
            logical: PathBuf::new(),
            invented: false,
            user: false,
        }
    }

    fn user(mut self, logical: PathBuf) -> Rec {
        self.user = true;
        self.logical = logical;
        self
    }

    fn at(mut self, logical: PathBuf) -> Rec {
        self.logical = logical;
        self
    }

    fn by(mut self, importer: &str) -> Rec {
        self.imported_by = Some(importer.to_string());
        self
    }

    /// The place, to merge a file listed twice (an AGENTS.md that CLAUDE.md imports is one file that both agents read).
    fn key(&self) -> String {
        let prefix = if self.state == KnowledgeFileState::Outside {
            'x'
        } else if self.user {
            'u'
        } else {
            'p'
        };
        format!("{prefix}:{}", self.from)
    }

    pub(super) fn id(&self) -> String {
        file_id(&[self.scope.as_str(), &self.key()])
    }

    pub(super) fn previewable(&self) -> bool {
        (self.path.is_some() || self.invented)
            && matches!(
                self.state,
                KnowledgeFileState::Read
                    | KnowledgeFileState::OnDemand
                    | KnowledgeFileState::NeedsApproval
            )
    }

    pub(super) fn out(&self) -> KnowledgeFile {
        KnowledgeFile {
            id: self.id(),
            name: self.name.clone(),
            kind: self.kind,
            agents: self.agents.clone(),
            scope: self.scope,
            from: self.from.clone(),
            imported_by: self.imported_by.clone(),
            state: self.state,
            bytes: self.bytes,
            modified_at: self.modified,
            previewable: self.previewable(),
        }
    }
}

#[derive(Debug, Default, Clone)]
pub(super) struct Files {
    pub(super) recs: Vec<Rec>,
    pub(super) truncated: bool,
}

/// What looking at one path told.
enum Probe {
    Ok { bytes: u64, modified: Option<u64> },
    Missing,
    Unreadable,
    TooLarge(u64),
    Link,
}

/// One open that refuses a link, a FIFO, a device and a file with several names (`safeio`), then what the opened file says.
fn probe(path: &Path) -> Probe {
    let file = match open_regular_single(path) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Probe::Missing,
        // `O_NOFOLLOW` on a link, or a second name for the file: it may lead anywhere.
        Err(e) if e.raw_os_error() == Some(libc::ELOOP) || e.to_string() == SEVERAL_NAMES => {
            return Probe::Link
        }
        Err(_) => return Probe::Unreadable,
    };
    let Ok(meta) = file.metadata() else {
        return Probe::Unreadable;
    };
    if meta.len() > MAX_FILE_BYTES {
        return Probe::TooLarge(meta.len());
    }
    Probe::Ok {
        bytes: meta.len(),
        modified: meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_millis() as u64),
    }
}

/// `root/<rel>` with no link on the way (`capabilities::walk_real`). `rel` must be made of plain names.
fn repo_path(root: &Path, rel: &Path, last_is_file: bool) -> Option<PathBuf> {
    let parts: Vec<&str> = rel
        .components()
        .map(|c| match c {
            Component::Normal(p) => p.to_str(),
            _ => None,
        })
        .collect::<Option<_>>()?;
    walk_real(root, &parts, last_is_file)
}

/// Resolves a path in the person's own folders: a link is followed only when it lands inside one of `allowed` (dotfile managers
/// link `~/.claude/CLAUDE.md`).
fn resolve_user(path: &Path, allowed: &[PathBuf]) -> Option<PathBuf> {
    let is_link = std::fs::symlink_metadata(path)
        .map(|m| m.file_type().is_symlink())
        .ok()?;
    if is_link {
        contained(path, allowed)
    } else {
        Some(path.to_path_buf())
    }
}

/// A path without `.` and `..`, resolved lexically. `None` if it climbs above its start.
fn normalize(path: &Path) -> Option<PathBuf> {
    let mut out = PathBuf::new();
    for c in path.components() {
        match c {
            Component::ParentDir => {
                if !out.pop() {
                    return None;
                }
            }
            Component::CurDir => {}
            other => out.push(other.as_os_str()),
        }
    }
    Some(out)
}

/// A display path for something that is outside the home folder and the project: its last two segments.
fn tail(path: &Path) -> String {
    let parts: Vec<String> = path
        .components()
        .filter_map(|c| match c {
            Component::Normal(s) => Some(s.to_string_lossy().into_owned()),
            _ => None,
        })
        .collect();
    let n = parts.len();
    format!("…/{}", parts[n.saturating_sub(2)..].join("/"))
}

struct Walker<'a> {
    ctx: &'a ReadCtx,
    recs: Vec<Rec>,
    index: HashMap<String, usize>,
    truncated: bool,
    user_roots: Vec<PathBuf>,
}

impl<'a> Walker<'a> {
    fn new(ctx: &'a ReadCtx) -> Walker<'a> {
        Walker {
            user_roots: vec![
                ctx.home.clone(),
                ctx.claude_home.clone(),
                ctx.codex_dir.clone(),
            ],
            ctx,
            recs: Vec::new(),
            index: HashMap::new(),
            truncated: false,
        }
    }

    fn user_from(&self, logical: &Path) -> String {
        match logical.strip_prefix(&self.ctx.home) {
            Ok(rel) => clean_line(&rel.to_string_lossy(), 160),
            Err(_) => clean_line(&tail(logical), 160),
        }
    }

    /// Adds a record, or merges it into the one already listed for the same place.
    fn add(&mut self, mut rec: Rec) -> Option<usize> {
        let key = rec.key();
        if let Some(&i) = self.index.get(&key) {
            let old = &mut self.recs[i];
            for a in &rec.agents {
                if !old.agents.contains(a) {
                    old.agents.push(*a);
                }
            }
            if old.imported_by.is_none() {
                old.imported_by = rec.imported_by.take();
            }
            // A repository file that Claude Code would read waits for approval, whoever else reads it.
            if rec.state == KnowledgeFileState::NeedsApproval
                && old.state == KnowledgeFileState::Read
            {
                old.state = KnowledgeFileState::NeedsApproval;
            }
            return Some(i);
        }
        if self.recs.len() >= MAX_FILES {
            self.truncated = true;
            return None;
        }
        self.index.insert(key, self.recs.len());
        self.recs.push(rec);
        Some(self.recs.len() - 1)
    }

    /// State a repository file gets from who reads it and whether the repository is approved.
    fn repo_state(&self, agents: &[KnowledgeFileAgents], nested: bool) -> KnowledgeFileState {
        if agents.contains(&KnowledgeFileAgents::Claude) && !self.ctx.approved {
            KnowledgeFileState::NeedsApproval
        } else if nested {
            KnowledgeFileState::OnDemand
        } else {
            KnowledgeFileState::Read
        }
    }

    /// Looks at the file behind `rec` and records what was found.
    fn fill(rec: &mut Rec, path: PathBuf) {
        match probe(&path) {
            Probe::Ok { bytes, modified } => {
                rec.bytes = Some(bytes);
                rec.modified = modified;
                rec.path = Some(path);
            }
            Probe::Missing => rec.state = KnowledgeFileState::Missing,
            Probe::Unreadable => rec.state = KnowledgeFileState::Unreadable,
            Probe::TooLarge(n) => {
                rec.bytes = Some(n);
                rec.state = KnowledgeFileState::TooLarge;
            }
            Probe::Link => rec.state = KnowledgeFileState::LinkRefused,
        }
    }

    /// A file of the person's own folders, resolved inside `user_roots` when it is a link.
    fn fill_user(&self, rec: &mut Rec, logical: &Path) {
        match resolve_user(logical, &self.user_roots) {
            Some(real) => Self::fill(rec, real),
            None => rec.state = KnowledgeFileState::LinkRefused,
        }
    }

    /// A file of the person's own folders. Not listed when absent.
    fn user_file(
        &mut self,
        logical: PathBuf,
        kind: KnowledgeFileKind,
        agents: &[KnowledgeFileAgents],
    ) {
        if std::fs::symlink_metadata(&logical).is_err() {
            return;
        }
        let from = self.user_from(&logical);
        let mut rec = Rec::new(
            KnowledgeFileScope::User,
            kind,
            agents,
            from,
            KnowledgeFileState::Read,
        )
        .user(logical.clone());
        self.fill_user(&mut rec, &logical);
        self.add(rec);
    }

    /// A file of the repository at `rel` below the root. Not listed when absent.
    fn repo_file(
        &mut self,
        rel: &Path,
        kind: KnowledgeFileKind,
        agents: &[KnowledgeFileAgents],
        scope: KnowledgeFileScope,
    ) {
        let Some(root) = self.ctx.root.clone() else {
            return;
        };
        let from = clean_line(&rel.to_string_lossy(), 160);
        let state = self.repo_state(agents, scope == KnowledgeFileScope::Nested);
        let mut rec = Rec::new(scope, kind, agents, from, state).at(root.join(rel));
        let Some(path) = repo_path(&root, rel, true) else {
            return;
        };
        Self::fill(&mut rec, path);
        if rec.state != KnowledgeFileState::Missing {
            self.add(rec);
        }
    }

    /// The `.md` files of a rules folder and of its sub-folders (one level), in the person's folders or in the repository.
    fn rules(&mut self, user: bool) {
        use KnowledgeFileAgents::Claude;
        let (base, rel) = if user {
            (self.ctx.claude_home.clone(), PathBuf::from("rules"))
        } else if let Some(root) = self.ctx.root.clone() {
            (root, PathBuf::from(".claude/rules"))
        } else {
            return;
        };
        let dir = base.join(&rel);
        if !user && !repo_path(&base, &rel, false).is_some_and(|d| d == dir) {
            return;
        }
        for e in list(&dir).into_iter().flatten() {
            if e.is_link && (!user || !e.is_dir) {
                continue;
            }
            let subs = if e.is_dir && !e.is_link {
                list(&e.path)
                    .into_iter()
                    .flatten()
                    .filter(|s| s.name.ends_with(".md") && s.is_file)
                    .map(|s| (rel.join(&e.name).join(&s.name), s.path))
                    .collect()
            } else if e.name.ends_with(".md") && !e.is_dir {
                vec![(rel.join(&e.name), e.path.clone())]
            } else {
                Vec::new()
            };
            for (r, path) in subs {
                if user {
                    self.user_file(path, KnowledgeFileKind::Rules, &[Claude]);
                } else {
                    self.repo_file(
                        &r,
                        KnowledgeFileKind::Rules,
                        &[Claude],
                        KnowledgeFileScope::Project,
                    );
                }
            }
        }
    }

    fn user_files(&mut self) {
        use KnowledgeFileAgents::{Claude, Codex};
        let claude = self.ctx.claude_home.clone();
        self.user_file(
            claude.join("CLAUDE.md"),
            KnowledgeFileKind::Instructions,
            &[Claude],
        );
        self.rules(true);
        let codex = self.ctx.codex_dir.clone();
        for name in ["AGENTS.override.md", "AGENTS.md"] {
            self.user_file(codex.join(name), KnowledgeFileKind::Instructions, &[Codex]);
        }
    }

    fn project_files(&mut self) {
        use KnowledgeFileAgents::{Claude, Codex};
        use KnowledgeFileKind::{Instructions, Local};
        let rows: [(&str, KnowledgeFileKind, KnowledgeFileAgents); 5] = [
            ("CLAUDE.md", Instructions, Claude),
            (".claude/CLAUDE.md", Instructions, Claude),
            ("CLAUDE.local.md", Local, Claude),
            ("AGENTS.override.md", Instructions, Codex),
            ("AGENTS.md", Instructions, Codex),
        ];
        for (rel, kind, agent) in rows {
            self.repo_file(Path::new(rel), kind, &[agent], KnowledgeFileScope::Project);
        }
        self.rules(false);
    }

    /// CLAUDE.md, CLAUDE.local.md and AGENTS.md in sub-folders of the project, breadth first, bounded; no hidden folder, no
    /// dependency folder, no link.
    fn nested_files(&mut self) {
        use KnowledgeFileAgents::{Claude, Codex};
        let Some(root) = self.ctx.root.clone() else {
            return;
        };
        let mut queue: VecDeque<(PathBuf, usize)> = VecDeque::from([(PathBuf::new(), 0)]);
        let (mut seen_dirs, mut found) = (0usize, 0usize);
        while let Some((rel, depth)) = queue.pop_front() {
            if seen_dirs >= MAX_NESTED_DIRS || found >= MAX_NESTED_FILES {
                self.truncated = true;
                break;
            }
            seen_dirs += 1;
            for e in list(&root.join(&rel)).into_iter().flatten() {
                if e.is_link {
                    continue;
                }
                if e.is_dir {
                    if depth < MAX_NESTED_DEPTH
                        && !e.name.starts_with('.')
                        && !SKIPPED_DIRS.contains(&e.name.as_str())
                    {
                        queue.push_back((rel.join(&e.name), depth + 1));
                    }
                    continue;
                }
                if rel.as_os_str().is_empty() {
                    continue;
                }
                let (kind, agent) = match e.name.as_str() {
                    "CLAUDE.md" => (KnowledgeFileKind::Instructions, Claude),
                    "CLAUDE.local.md" => (KnowledgeFileKind::Local, Claude),
                    "AGENTS.md" | "AGENTS.override.md" => (KnowledgeFileKind::Instructions, Codex),
                    _ => continue,
                };
                found += 1;
                self.repo_file(
                    &rel.join(&e.name),
                    kind,
                    &[agent],
                    KnowledgeFileScope::Nested,
                );
            }
        }
    }

    /// Follows the `@` imports of the files Claude Code reads, as it does (five levels), without leaving the project (or, for the
    /// person's own files, the home folder).
    fn imports(&mut self) {
        let mut done: HashSet<String> = HashSet::new();
        let mut queue: VecDeque<(usize, usize)> = (0..self.recs.len())
            .filter(|&i| self.recs[i].agents.contains(&KnowledgeFileAgents::Claude))
            .map(|i| (i, 0))
            .collect();
        while let Some((i, depth)) = queue.pop_front() {
            if depth >= MAX_IMPORT_DEPTH || !done.insert(self.recs[i].key()) {
                continue;
            }
            let Some(text) = self.recs[i]
                .path
                .as_ref()
                .and_then(|p| read_head(p, IMPORT_SCAN_BYTES))
            else {
                continue;
            };
            let importer = self.recs[i].clone();
            for raw in extract_imports(&text) {
                if let Some(j) = self.import(&raw, &importer) {
                    if self.recs[j].path.is_some() {
                        queue.push_back((j, depth + 1));
                    }
                }
            }
        }
    }

    /// One `@` import of `importer`. Returns the record it is listed as.
    fn import(&mut self, raw: &str, importer: &Rec) -> Option<usize> {
        let dir = importer.logical.parent().unwrap_or(Path::new(""));
        let wanted = if let Some(rest) = raw.strip_prefix("~/") {
            self.ctx.home.join(rest)
        } else if raw.starts_with('/') {
            PathBuf::from(raw)
        } else {
            dir.join(raw)
        };
        let outside = |w: &mut Walker, shown: &Path| {
            let rec = Rec::new(
                KnowledgeFileScope::Import,
                KnowledgeFileKind::Instructions,
                &[KnowledgeFileAgents::Claude],
                clean_line(&tail(shown), 160),
                KnowledgeFileState::Outside,
            )
            .by(&importer.from);
            w.add(rec)
        };
        let Some(logical) = normalize(&wanted) else {
            return outside(self, Path::new(raw));
        };
        let claude = [KnowledgeFileAgents::Claude];
        if importer.user {
            // The person's own files may import inside their home folder (and the Claude and Codex folders).
            if !self.user_roots.iter().any(|a| logical.starts_with(a)) {
                return outside(self, &logical);
            }
            let from = self.user_from(&logical);
            let mut rec = Rec::new(
                KnowledgeFileScope::Import,
                KnowledgeFileKind::Instructions,
                &claude,
                from,
                KnowledgeFileState::Read,
            )
            .user(logical.clone())
            .by(&importer.from);
            self.fill_user(&mut rec, &logical);
            return self.add(rec);
        }
        // A repository's files may only import inside the repository.
        let root = self.ctx.root.clone()?;
        let Ok(rel) = logical.strip_prefix(&root) else {
            return outside(self, &logical);
        };
        let from = clean_line(&rel.to_string_lossy(), 160);
        let state = self.repo_state(&claude, false);
        let mut rec = Rec::new(
            KnowledgeFileScope::Import,
            KnowledgeFileKind::Instructions,
            &claude,
            from,
            state,
        )
        .at(logical.clone())
        .by(&importer.from);
        match repo_path(&root, rel, true) {
            Some(path) => Self::fill(&mut rec, path),
            None => rec.state = KnowledgeFileState::LinkRefused,
        }
        self.add(rec)
    }
}

/// Everything the agents read on their own, for a project. Pure reading.
fn read_files(ctx: &ReadCtx) -> Files {
    let mut w = Walker::new(ctx);
    w.user_files();
    w.project_files();
    w.nested_files();
    w.imports();
    let rank = |s: KnowledgeFileScope| match s {
        KnowledgeFileScope::User => 0,
        KnowledgeFileScope::Project => 1,
        KnowledgeFileScope::Nested => 2,
        KnowledgeFileScope::Import => 3,
    };
    w.recs
        .sort_by(|a, b| (rank(a.scope), &a.from).cmp(&(rank(b.scope), &b.from)));
    Files {
        recs: w.recs,
        truncated: w.truncated,
    }
}

/// The text of one file, neutralised and masked, cut at [`PREVIEW_BYTES`]. `None` if it cannot be read as a regular, single-name file
/// now (`read_head` refuses a file that turned into a link since it was listed).
pub(super) fn preview(rec: &Rec) -> Option<(String, bool, u64)> {
    let text = read_head(rec.path.as_ref()?, PREVIEW_BYTES + 1)?;
    let cut = clip_bytes(&text, PREVIEW_BYTES);
    let (clean, redactions) = clean_preview(cut);
    Some((clean, cut.len() < text.len(), redactions))
}

// --- A short cache ------------------------------------------------------------------------------------------------------------

pub(super) struct CacheEntry {
    ctx_key: String,
    at: u64,
    /// The places whose change makes the read stale: the usual instruction files and folders, and every file that was listed.
    paths: Vec<PathBuf>,
    stamps: Vec<Stamp>,
    files: Files,
}

fn watched(ctx: &ReadCtx) -> Vec<PathBuf> {
    let mut v = vec![
        ctx.claude_home.join("CLAUDE.md"),
        ctx.claude_home.join("rules"),
        ctx.codex_dir.join("AGENTS.md"),
        ctx.codex_dir.join("AGENTS.override.md"),
    ];
    if let Some(root) = &ctx.root {
        v.push(root.clone());
        v.extend(
            [
                "CLAUDE.md",
                "CLAUDE.local.md",
                "AGENTS.md",
                "AGENTS.override.md",
                ".claude",
                ".claude/CLAUDE.md",
                ".claude/rules",
            ]
            .map(|p| root.join(p)),
        );
    }
    v
}

/// The files, reused while what they came from keeps the same modification time and size, for a few seconds.
pub(super) fn read_cached(cache: &Mutex<Option<CacheEntry>>, ctx: &ReadCtx) -> Files {
    let key = format!("{ctx:?}");
    let now = now_ms();
    if let Ok(guard) = cache.lock() {
        if let Some(e) = guard.as_ref() {
            let fresh = now.saturating_sub(e.at) < CACHE_MS;
            if fresh
                && e.ctx_key == key
                && e.paths
                    .iter()
                    .map(|p| stamp(p))
                    .eq(e.stamps.iter().copied())
            {
                return e.files.clone();
            }
        }
    }
    let files = read_files(ctx);
    let mut paths = watched(ctx);
    paths.extend(files.recs.iter().filter_map(|r| r.path.clone()));
    let stamps = paths.iter().map(|p| stamp(p)).collect();
    if let Ok(mut guard) = cache.lock() {
        *guard = Some(CacheEntry {
            ctx_key: key,
            at: now,
            paths,
            stamps,
            files: files.clone(),
        });
    }
    files
}

#[cfg(test)]
mod tests {
    use super::*;
    use shelltown_core::ids::random_hex;
    use std::fs;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "mt-know-{name}-{}-{}",
            std::process::id(),
            random_hex(6)
        ));
        fs::create_dir_all(&dir).unwrap();
        fs::canonicalize(dir).unwrap()
    }

    struct Bench {
        base: PathBuf,
        home: PathBuf,
        repo: PathBuf,
    }

    fn bench(name: &str) -> Bench {
        let base = temp(name);
        let home = base.join("home");
        let repo = base.join("repo");
        fs::create_dir_all(home.join(".claude")).unwrap();
        fs::create_dir_all(home.join(".codex")).unwrap();
        fs::create_dir_all(&repo).unwrap();
        Bench { base, home, repo }
    }

    fn ctx(b: &Bench, approved: bool) -> ReadCtx {
        ReadCtx {
            home: b.home.clone(),
            claude_home: b.home.join(".claude"),
            codex_dir: b.home.join(".codex"),
            root: Some(b.repo.clone()),
            approved,
        }
    }

    fn find<'a>(f: &'a Files, from: &str) -> &'a Rec {
        f.recs.iter().find(|r| r.from == from).unwrap_or_else(|| {
            panic!(
                "{from} missing in {:?}",
                f.recs.iter().map(|r| &r.from).collect::<Vec<_>>()
            )
        })
    }

    #[test]
    fn lists_every_kind_of_instruction_file_with_who_reads_it() {
        let b = bench("kinds");
        fs::write(b.home.join(".claude/CLAUDE.md"), "own").unwrap();
        fs::create_dir_all(b.home.join(".claude/rules")).unwrap();
        fs::write(b.home.join(".claude/rules/mine.md"), "rule").unwrap();
        fs::write(b.home.join(".codex/AGENTS.md"), "codex own").unwrap();
        fs::write(
            b.repo.join("CLAUDE.md"),
            "See @docs/style.md and @AGENTS.md and @missing.md.\n",
        )
        .unwrap();
        fs::write(b.repo.join("AGENTS.md"), "agents").unwrap();
        fs::write(b.repo.join("CLAUDE.local.md"), "local").unwrap();
        fs::create_dir_all(b.repo.join(".claude/rules")).unwrap();
        fs::write(b.repo.join(".claude/CLAUDE.md"), "dot").unwrap();
        fs::write(b.repo.join(".claude/rules/testing.md"), "t").unwrap();
        fs::create_dir_all(b.repo.join("docs")).unwrap();
        fs::write(b.repo.join("docs/style.md"), "style").unwrap();
        fs::create_dir_all(b.repo.join("web")).unwrap();
        fs::write(b.repo.join("web/CLAUDE.md"), "web").unwrap();
        fs::create_dir_all(b.repo.join("node_modules/dep")).unwrap();
        fs::write(b.repo.join("node_modules/dep/CLAUDE.md"), "dep").unwrap();
        fs::create_dir_all(b.repo.join(".hidden")).unwrap();
        fs::write(b.repo.join(".hidden/AGENTS.md"), "hidden").unwrap();

        let f = read_files(&ctx(&b, true));
        let user = find(&f, ".claude/CLAUDE.md");
        assert_eq!(
            (user.scope, user.state),
            (KnowledgeFileScope::User, KnowledgeFileState::Read)
        );
        assert_eq!(
            find(&f, ".claude/rules/mine.md").kind,
            KnowledgeFileKind::Rules
        );
        assert_eq!(
            find(&f, ".codex/AGENTS.md").agents,
            vec![KnowledgeFileAgents::Codex]
        );
        let claude = find(&f, "CLAUDE.md");
        assert_eq!(
            (claude.scope, claude.state),
            (KnowledgeFileScope::Project, KnowledgeFileState::Read)
        );
        assert_eq!(find(&f, "CLAUDE.local.md").kind, KnowledgeFileKind::Local);
        assert_eq!(
            find(&f, ".claude/rules/testing.md").kind,
            KnowledgeFileKind::Rules
        );
        // AGENTS.md is read by Codex, and by Claude Code too because CLAUDE.md imports it: one file, both agents.
        let agents = find(&f, "AGENTS.md");
        assert_eq!(
            agents.agents,
            vec![KnowledgeFileAgents::Codex, KnowledgeFileAgents::Claude]
        );
        assert_eq!(agents.imported_by.as_deref(), Some("CLAUDE.md"));
        assert_eq!(f.recs.iter().filter(|r| r.from == "AGENTS.md").count(), 1);
        let style = find(&f, "docs/style.md");
        assert_eq!(
            (style.scope, style.imported_by.as_deref()),
            (KnowledgeFileScope::Import, Some("CLAUDE.md"))
        );
        assert_eq!(find(&f, "missing.md").state, KnowledgeFileState::Missing);
        let nested = find(&f, "web/CLAUDE.md");
        assert_eq!(
            (nested.scope, nested.state),
            (KnowledgeFileScope::Nested, KnowledgeFileState::OnDemand)
        );
        assert!(!f
            .recs
            .iter()
            .any(|r| r.from.contains("node_modules") || r.from.contains(".hidden")));
        // No absolute path anywhere.
        for r in &f.recs {
            assert!(
                !r.from.starts_with('/') && !r.from.contains(b.base.to_str().unwrap()),
                "{}",
                r.from
            );
            assert!(!r.out().from.contains("mt-know"));
        }
    }

    #[test]
    fn an_unapproved_repository_is_listed_and_readable_but_held_back_for_claude() {
        let b = bench("unapproved");
        fs::write(b.repo.join("CLAUDE.md"), "claude").unwrap();
        fs::write(b.repo.join("AGENTS.md"), "codex").unwrap();
        fs::create_dir_all(b.repo.join("sub")).unwrap();
        fs::write(b.repo.join("sub/CLAUDE.md"), "nested").unwrap();
        let f = read_files(&ctx(&b, false));
        assert_eq!(
            find(&f, "CLAUDE.md").state,
            KnowledgeFileState::NeedsApproval
        );
        assert_eq!(
            find(&f, "sub/CLAUDE.md").state,
            KnowledgeFileState::NeedsApproval
        );
        // Codex has its own rules about a folder; Shelltown's approval concerns Claude Code's settings sources.
        assert_eq!(find(&f, "AGENTS.md").state, KnowledgeFileState::Read);
        // Still shown, as inert text.
        let (text, truncated, _) = preview(find(&f, "CLAUDE.md")).unwrap();
        assert_eq!((text.as_str(), truncated), ("claude", false));
    }

    #[test]
    fn imports_never_leave_the_project_and_never_follow_a_link() {
        let b = bench("confine");
        let secret = b.base.join("secret.md");
        fs::write(&secret, "TOP SECRET").unwrap();
        fs::write(b.home.join("private.md"), "home private").unwrap();
        fs::write(
            b.repo.join("CLAUDE.md"),
            "@../secret.md @~/private.md @/etc/hosts @linked.md @linked-dir/x.md @hard.md @fifo.md\n",
        )
        .unwrap();
        std::os::unix::fs::symlink(&secret, b.repo.join("linked.md")).unwrap();
        std::os::unix::fs::symlink(&b.base, b.repo.join("linked-dir")).unwrap();
        fs::write(b.base.join("target.md"), "t").unwrap();
        fs::hard_link(b.base.join("target.md"), b.repo.join("hard.md")).unwrap();
        let fifo = std::ffi::CString::new(b.repo.join("fifo.md").to_str().unwrap()).unwrap();
        unsafe { libc::mkfifo(fifo.as_ptr(), 0o600) };

        let f = read_files(&ctx(&b, true));
        for r in f
            .recs
            .iter()
            .filter(|r| r.scope == KnowledgeFileScope::Import)
        {
            assert!(
                r.path.is_none(),
                "{} must not be readable: {:?}",
                r.from,
                r.state
            );
            assert!(!r.previewable());
        }
        let states: Vec<(String, KnowledgeFileState)> = f
            .recs
            .iter()
            .filter(|r| r.scope == KnowledgeFileScope::Import)
            .map(|r| (r.name.clone(), r.state))
            .collect();
        let state_of = |n: &str| {
            states
                .iter()
                .find(|(name, _)| name == n)
                .unwrap_or_else(|| panic!("{n}: {states:?}"))
                .1
        };
        assert_eq!(state_of("secret.md"), KnowledgeFileState::Outside);
        assert_eq!(
            state_of("private.md"),
            KnowledgeFileState::Outside,
            "a repository file cannot reach the home folder"
        );
        assert_eq!(state_of("hosts"), KnowledgeFileState::Outside);
        assert_eq!(state_of("linked.md"), KnowledgeFileState::LinkRefused);
        assert_eq!(state_of("x.md"), KnowledgeFileState::LinkRefused);
        assert_eq!(state_of("hard.md"), KnowledgeFileState::LinkRefused);
        assert_eq!(state_of("fifo.md"), KnowledgeFileState::Unreadable);
        let all = format!("{:?}", f.recs.iter().map(Rec::out).collect::<Vec<_>>());
        assert!(
            !all.contains("TOP SECRET") && !all.contains(b.base.to_str().unwrap()),
            "{all}"
        );
    }

    #[test]
    fn a_link_at_the_root_or_in_a_folder_of_a_repository_is_refused() {
        let b = bench("rootlinks");
        let outside = b.base.join("outside");
        fs::create_dir_all(outside.join("rules")).unwrap();
        fs::write(outside.join("CLAUDE.md"), "x").unwrap();
        fs::write(outside.join("rules/a.md"), "x").unwrap();
        std::os::unix::fs::symlink(outside.join("CLAUDE.md"), b.repo.join("CLAUDE.md")).unwrap();
        fs::create_dir_all(b.repo.join(".claude")).unwrap();
        std::os::unix::fs::symlink(outside.join("rules"), b.repo.join(".claude/rules")).unwrap();
        std::os::unix::fs::symlink(&outside, b.repo.join("web")).unwrap();
        let f = read_files(&ctx(&b, true));
        assert_eq!(find(&f, "CLAUDE.md").state, KnowledgeFileState::LinkRefused);
        assert!(
            !f.recs
                .iter()
                .any(|r| r.from.starts_with(".claude/rules") || r.from.starts_with("web")),
            "{:?}",
            f.recs.iter().map(|r| &r.from).collect::<Vec<_>>()
        );
    }

    #[test]
    fn the_persons_own_files_may_be_links_that_stay_in_their_folders() {
        let b = bench("dotfiles");
        let dotfiles = b.home.join("dotfiles");
        fs::create_dir_all(&dotfiles).unwrap();
        fs::write(dotfiles.join("claude.md"), "from dotfiles @shared.md").unwrap();
        fs::write(dotfiles.join("shared.md"), "shared").unwrap();
        std::os::unix::fs::symlink(dotfiles.join("claude.md"), b.home.join(".claude/CLAUDE.md"))
            .unwrap();
        // A link that leaves the home folder is refused.
        let away = b.base.join("away.md");
        fs::write(&away, "away").unwrap();
        std::os::unix::fs::symlink(&away, b.home.join(".codex/AGENTS.md")).unwrap();
        let mut c = ctx(&b, true);
        c.root = None;
        let f = read_files(&c);
        assert_eq!(
            find(&f, ".claude/CLAUDE.md").state,
            KnowledgeFileState::Read
        );
        assert!(find(&f, ".claude/CLAUDE.md").path.is_some());
        assert_eq!(
            find(&f, ".codex/AGENTS.md").state,
            KnowledgeFileState::LinkRefused
        );
        assert!(find(&f, ".codex/AGENTS.md").path.is_none());
        // Its `@shared.md` is relative to where the link sits (the .claude folder), not to the link's target.
        assert!(f.recs.iter().any(|r| r.name == "shared.md"));
    }

    #[test]
    fn imports_stop_at_five_levels_and_on_a_cycle() {
        let b = bench("depth");
        fs::write(b.repo.join("CLAUDE.md"), "@a1.md\n").unwrap();
        for i in 1..=7 {
            fs::write(b.repo.join(format!("a{i}.md")), format!("@a{}.md\n", i + 1)).unwrap();
        }
        fs::write(b.repo.join("a8.md"), "@CLAUDE.md\n").unwrap();
        let f = read_files(&ctx(&b, true));
        let listed: Vec<&str> = f
            .recs
            .iter()
            .filter(|r| r.scope == KnowledgeFileScope::Import)
            .map(|r| r.from.as_str())
            .collect();
        assert!(
            listed.contains(&"a5.md") && !listed.contains(&"a7.md"),
            "{listed:?}"
        );
        // A cycle back to CLAUDE.md does not loop and does not duplicate it.
        let cyc = bench("cycle");
        fs::write(cyc.repo.join("CLAUDE.md"), "@b.md\n").unwrap();
        fs::write(cyc.repo.join("b.md"), "@CLAUDE.md\n").unwrap();
        let g = read_files(&ctx(&cyc, true));
        assert_eq!(g.recs.iter().filter(|r| r.from == "CLAUDE.md").count(), 1);
    }

    #[test]
    fn size_limits_and_hostile_text() {
        let b = bench("hostile");
        fs::write(
            b.repo.join("CLAUDE.md"),
            vec![b'a'; (MAX_FILE_BYTES + 1) as usize],
        )
        .unwrap();
        fs::write(
            b.repo.join("AGENTS.md"),
            "Hi \u{1b}]52;c;QUJD\u{7}\u{202e}evil\npassword = \"ghp_abcdefghijklmnopqrstuvwxyz0123456789ABCD\"\n".to_string() + &"x".repeat(PREVIEW_BYTES * 2),
        )
        .unwrap();
        let f = read_files(&ctx(&b, true));
        assert_eq!(find(&f, "CLAUDE.md").state, KnowledgeFileState::TooLarge);
        assert!(preview(find(&f, "CLAUDE.md")).is_none());
        let (text, truncated, redactions) = preview(find(&f, "AGENTS.md")).unwrap();
        assert!(truncated);
        assert!(
            !text.contains('\u{1b}') && !text.contains('\u{202e}') && !text.contains("ghp_abcdef"),
            "{}",
            &text[..120]
        );
        assert!(redactions >= 1);
        assert!(text.len() <= PREVIEW_BYTES + 64);
    }

    #[test]
    fn a_file_replaced_by_a_link_after_listing_is_not_previewed() {
        let b = bench("swap");
        fs::write(b.repo.join("AGENTS.md"), "fine").unwrap();
        let f = read_files(&ctx(&b, true));
        let rec = find(&f, "AGENTS.md").clone();
        assert!(preview(&rec).is_some());
        let secret = b.base.join("secret");
        fs::write(&secret, "SECRET").unwrap();
        fs::remove_file(b.repo.join("AGENTS.md")).unwrap();
        std::os::unix::fs::symlink(&secret, b.repo.join("AGENTS.md")).unwrap();
        assert!(preview(&rec).is_none());
    }

    #[test]
    fn many_nested_files_are_bounded() {
        let b = bench("many");
        for i in 0..80 {
            let d = b.repo.join(format!("pkg{i:03}"));
            fs::create_dir_all(&d).unwrap();
            fs::write(d.join("CLAUDE.md"), "x").unwrap();
        }
        let f = read_files(&ctx(&b, true));
        assert!(f.recs.len() <= MAX_FILES);
        assert!(
            f.recs
                .iter()
                .filter(|r| r.scope == KnowledgeFileScope::Nested)
                .count()
                <= MAX_NESTED_FILES
        );
        assert!(f.truncated);
    }

    #[test]
    fn the_read_is_reused_for_a_few_seconds_until_a_listed_file_changes() {
        let b = bench("cache");
        fs::write(b.repo.join("CLAUDE.md"), "one").unwrap();
        let cache = Mutex::new(None);
        let c = ctx(&b, true);
        assert!(!read_cached(&cache, &c).truncated);
        // Marked in the cache: a second read that comes back marked did not read the disk again.
        cache.lock().unwrap().as_mut().unwrap().files.truncated = true;
        assert!(
            read_cached(&cache, &c).truncated,
            "reused while nothing changed"
        );
        fs::write(b.repo.join("CLAUDE.md"), "one, changed").unwrap();
        assert!(
            !read_cached(&cache, &c).truncated,
            "a listed file changed: read again"
        );
        cache.lock().unwrap().as_mut().unwrap().files.truncated = true;
        // Another approval state is another read.
        assert!(!read_cached(&cache, &ctx(&b, false)).truncated);
    }
}
