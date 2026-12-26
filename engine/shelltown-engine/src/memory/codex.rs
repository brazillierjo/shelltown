//! Codex's memories: `memories_1.sqlite` (`stage1_outputs`) read through a read-only connection that runs nothing of the
//! database's own, each thread tied to its project through `state_5.sqlite`. A schema the engine does not know is reported.
use super::claude::worktree_dirs;
use super::empty;
use rusqlite::{Connection, OpenFlags};
use shelltown_core::codexlog::canonical_cwd;
use shelltown_core::gitdetect::detect_project;
use shelltown_core::memory::{clean_body, clean_line, first_line, memory_id, MAX_ENTRIES};
use shelltown_core::protocol::*;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::time::Duration;

/// Codex rows read, newest first.
const MAX_CODEX_ROWS: usize = 2_000;

/// One memory row, with the folder and the title of its thread once known.
pub(super) struct CodexRow {
    thread_id: String,
    cwd: Option<String>,
    thread_title: Option<String>,
    slug: Option<String>,
    summary: String,
    text: String,
    at: u64,
}

/// What reading Codex's memories gave.
pub(super) enum CodexLoad {
    NotInstalled,
    Failed(MemoryProviderStatus),
    Rows(Vec<CodexRow>),
}

fn classify(e: &rusqlite::Error) -> MemoryProviderStatus {
    match e {
        rusqlite::Error::SqliteFailure(f, _) => match f.code {
            rusqlite::ErrorCode::DatabaseBusy
            | rusqlite::ErrorCode::DatabaseLocked
            | rusqlite::ErrorCode::CannotOpen
            | rusqlite::ErrorCode::PermissionDenied
            | rusqlite::ErrorCode::ReadOnly => MemoryProviderStatus::Unreadable,
            _ => MemoryProviderStatus::UnsupportedFormat,
        },
        _ => MemoryProviderStatus::UnsupportedFormat,
    }
}

/// Opens a Codex database for reading only. Codex writes at the same time (WAL): this connection writes no data, takes no write
/// lock and never waits long for one. Limit, said plainly: on a WAL database whose writer has closed, SQLite may still create
/// the `-wal` and `-shm` side files next to it (no data in them); `immutable=1` would avoid that but is unsafe while Codex writes.
fn open_ro(path: &Path) -> Result<Connection, MemoryProviderStatus> {
    let conn = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(|e| classify(&e))?;
    conn.busy_timeout(Duration::from_millis(250))
        .map_err(|e| classify(&e))?;
    // A hostile database must not run anything of its own (views, triggers) while being read. A failure here means the
    // database cannot be read safely: degrade, do not read it anyway.
    conn.execute_batch("PRAGMA query_only = ON; PRAGMA trusted_schema = OFF")
        .map_err(|e| classify(&e))?;
    Ok(conn)
}

fn has_columns(
    conn: &Connection,
    table: &str,
    wanted: &[&str],
) -> Result<bool, MemoryProviderStatus> {
    let mut stmt = conn
        .prepare(&format!("SELECT name FROM pragma_table_info('{table}')"))
        .map_err(|e| classify(&e))?;
    let names: HashSet<String> = stmt
        .query_map([], |r| r.get::<_, String>(0))
        .map_err(|e| classify(&e))?
        .flatten()
        .collect();
    Ok(wanted.iter().all(|w| names.contains(*w)))
}

/// Codex counts in seconds; accept milliseconds too.
fn to_ms(v: i64) -> u64 {
    let v = v.max(0) as u64;
    if v < 100_000_000_000 {
        v * 1000
    } else {
        v
    }
}

/// Every memory row of Codex, newest first, with the texts or (`with_text` false) without them.
pub(super) fn load_codex(codex_dir: &Path, with_text: bool) -> CodexLoad {
    if !codex_dir.is_dir() {
        return CodexLoad::NotInstalled;
    }
    let mem_path = codex_dir.join("memories_1.sqlite");
    if !mem_path.is_file() {
        // Codex is there, but has written no memory yet.
        return CodexLoad::Rows(Vec::new());
    }
    match load_codex_rows(codex_dir, &mem_path, with_text) {
        Ok(rows) => CodexLoad::Rows(rows),
        Err(status) => CodexLoad::Failed(status),
    }
}

fn load_codex_rows(
    codex_dir: &Path,
    mem_path: &Path,
    with_text: bool,
) -> Result<Vec<CodexRow>, MemoryProviderStatus> {
    let mem = open_ro(mem_path)?;
    if !has_columns(
        &mem,
        "stage1_outputs",
        &[
            "thread_id",
            "raw_memory",
            "rollout_summary",
            "rollout_slug",
            "generated_at",
        ],
    )? {
        return Err(MemoryProviderStatus::UnsupportedFormat);
    }
    let sql = if with_text {
        "SELECT thread_id, rollout_slug, rollout_summary, raw_memory, generated_at FROM stage1_outputs ORDER BY generated_at DESC LIMIT ?1"
    } else {
        "SELECT thread_id, rollout_slug, '', '', generated_at FROM stage1_outputs ORDER BY generated_at DESC LIMIT ?1"
    };
    let mut stmt = mem.prepare(sql).map_err(|e| classify(&e))?;
    let mapped = stmt
        .query_map([MAX_CODEX_ROWS as i64], |r| {
            Ok(CodexRow {
                thread_id: r.get::<_, String>(0)?,
                slug: r.get::<_, Option<String>>(1)?,
                summary: r.get::<_, String>(2)?,
                text: r.get::<_, String>(3)?,
                at: to_ms(r.get::<_, i64>(4)?),
                cwd: None,
                thread_title: None,
            })
        })
        .map_err(|e| classify(&e))?;
    let mut rows: Vec<CodexRow> = mapped.flatten().collect();
    if rows.is_empty() {
        return Ok(rows);
    }
    // The folder of each thread: `state_5.sqlite`, table `threads`.
    let state = open_ro(&codex_dir.join("state_5.sqlite"))?;
    if !has_columns(&state, "threads", &["id", "cwd"])? {
        return Err(MemoryProviderStatus::UnsupportedFormat);
    }
    let has_title = has_columns(&state, "threads", &["title"])?;
    let sql = if has_title {
        "SELECT id, cwd, title FROM threads WHERE id = ?1"
    } else {
        "SELECT id, cwd, '' FROM threads WHERE id = ?1"
    };
    let mut one = state.prepare(sql).map_err(|e| classify(&e))?;
    for row in &mut rows {
        if let Ok((cwd, title)) = one.query_row([&row.thread_id], |r| {
            Ok((r.get::<_, String>(1)?, r.get::<_, String>(2)?))
        }) {
            row.cwd = Some(cwd);
            row.thread_title = Some(title).filter(|t| !t.trim().is_empty());
        }
    }
    Ok(rows)
}

/// Rows of this project: the thread's folder lies under the project root or one of its worktrees (a cheap prefix test), and
/// `detect_project` agrees it belongs to this root, the same rule that puts a session in a room.
fn codex_rows_of(rows: &[CodexRow], root: &str) -> Vec<usize> {
    let canon_root = canonical_cwd(root);
    let mut trees: Vec<String> = vec![canon_root.clone()];
    trees.extend(
        worktree_dirs(Path::new(root))
            .iter()
            .map(|w| canonical_cwd(w)),
    );
    let mut checked: HashMap<String, bool> = HashMap::new();
    let mut out = Vec::new();
    for (i, row) in rows.iter().enumerate() {
        let Some(cwd) = row.cwd.as_deref() else {
            continue;
        };
        let canon = canonical_cwd(cwd);
        if !trees.iter().any(|t| Path::new(&canon).starts_with(t)) {
            continue;
        }
        let ours = *checked.entry(canon.clone()).or_insert_with(|| {
            detect_project(Path::new(&canon))
                .is_some_and(|p| canonical_cwd(&p.root.to_string_lossy()) == canon_root)
        });
        if ours {
            out.push(i);
        }
    }
    out
}

fn codex_entry(row: &CodexRow) -> MemoryEntry {
    let text_src = if row.text.trim().is_empty() {
        &row.summary
    } else {
        &row.text
    };
    let title_src = row
        .slug
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| first_line(text_src));
    let summary_src = if row.summary.trim().is_empty() {
        first_line(text_src)
    } else {
        first_line(&row.summary)
    };
    let (text, truncated) = clean_body(text_src);
    let thread = clean_line(&row.thread_id, 64);
    MemoryEntry {
        id: memory_id("codex", &row.thread_id),
        provider: MemoryEntryProvider::Codex,
        title: clean_line(title_src, 200),
        summary: clean_line(summary_src, 400),
        type_: None,
        text,
        truncated,
        modified_at: row.at,
        origin: MemoryEntryOrigin {
            kind: MemoryEntryOriginKind::CodexThread,
            label: clean_line(row.thread_title.as_deref().unwrap_or("Codex"), 120),
            path: None,
            thread_id: Some(thread).filter(|t| !t.is_empty()),
        },
    }
}

/// The Codex memories of the project at `root`, and the latest among them.
pub(super) fn codex_provider(load: &CodexLoad, root: &str) -> (MemoryProvider, u64) {
    match load {
        CodexLoad::NotInstalled => (
            empty(
                MemoryProviderProvider::Codex,
                MemoryProviderStatus::NotInstalled,
            ),
            0,
        ),
        CodexLoad::Failed(status) => (empty(MemoryProviderProvider::Codex, *status), 0),
        CodexLoad::Rows(rows) => {
            let mut entries: Vec<MemoryEntry> = codex_rows_of(rows, root)
                .iter()
                .map(|i| codex_entry(&rows[*i]))
                .collect();
            let latest = entries.iter().map(|e| e.modified_at).max().unwrap_or(0);
            let truncated = entries.len() > MAX_ENTRIES;
            entries.truncate(MAX_ENTRIES);
            let mut p = empty(MemoryProviderProvider::Codex, MemoryProviderStatus::Ok);
            p.entries = entries;
            p.truncated = truncated;
            (p, latest)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::memory::tests::tmp;
    use crate::memory::worker::{load_codex_for_scan, read_project, scan_project};
    use crate::memory::ProjectJob;
    use std::fs;

    fn codex_fixture(dir: &Path, cwd_a: &str, cwd_b: &str) {
        fs::create_dir_all(dir).unwrap();
        let mem = Connection::open(dir.join("memories_1.sqlite")).unwrap();
        mem.execute_batch(
            "CREATE TABLE stage1_outputs (thread_id TEXT PRIMARY KEY, source_updated_at INTEGER NOT NULL, raw_memory TEXT NOT NULL, rollout_summary TEXT NOT NULL, rollout_slug TEXT, generated_at INTEGER NOT NULL, usage_count INTEGER, last_usage INTEGER, selected_for_phase2 INTEGER NOT NULL DEFAULT 0, selected_for_phase2_source_updated_at INTEGER);",
        )
        .unwrap();
        for (id, slug, at) in [
            ("t-a", "cache-fix", 1_790_000_000),
            ("t-b", "other-project", 1_780_000_000),
            ("t-c", "no-thread", 1_770_000_000),
        ] {
            mem.execute(
                "INSERT INTO stage1_outputs (thread_id, source_updated_at, raw_memory, rollout_summary, rollout_slug, generated_at) VALUES (?1, ?3, ?2, ?2, ?4, ?3)",
                rusqlite::params![id, format!("Memory text of {id}\nsecond line"), at, slug],
            )
            .unwrap();
        }
        let state = Connection::open(dir.join("state_5.sqlite")).unwrap();
        state
            .execute_batch("CREATE TABLE threads (id TEXT PRIMARY KEY, cwd TEXT NOT NULL, title TEXT NOT NULL DEFAULT '');")
            .unwrap();
        state
            .execute(
                "INSERT INTO threads (id, cwd, title) VALUES ('t-a', ?1, 'Fix the cache')",
                [cwd_a],
            )
            .unwrap();
        state
            .execute(
                "INSERT INTO threads (id, cwd, title) VALUES ('t-b', ?1, 'Elsewhere')",
                [cwd_b],
            )
            .unwrap();
    }

    #[test]
    fn codex_memories_are_read_read_only_and_attached_to_their_project() {
        let base = tmp("codex");
        let root = base.join("work/atlas");
        fs::create_dir_all(root.join(".git")).unwrap();
        fs::create_dir_all(root.join("engine")).unwrap();
        let elsewhere = base.join("work/other");
        fs::create_dir_all(elsewhere.join(".git")).unwrap();
        let codex = base.join("codex");
        codex_fixture(
            &codex,
            &root.join("engine").to_string_lossy(),
            &elsewhere.to_string_lossy(),
        );

        let job = ProjectJob {
            id: "prj_z".into(),
            root: root.to_string_lossy().into_owned(),
            cwds: vec![],
        };
        let all = read_project(&job, &base.join("no-claude"), &codex);
        assert_eq!(all[0].provider, MemoryProviderProvider::Claude);
        assert_eq!(all[0].status, MemoryProviderStatus::NotInstalled);
        let cx = &all[1];
        assert_eq!(cx.status, MemoryProviderStatus::Ok);
        assert_eq!(
            cx.entries.len(),
            1,
            "the thread of another project and the thread without a row stay out"
        );
        let e = &cx.entries[0];
        assert_eq!((e.title.as_str(), e.type_), ("cache-fix", None));
        assert_eq!(e.origin.label, "Fix the cache");
        assert_eq!(e.origin.thread_id.as_deref(), Some("t-a"));
        assert_eq!(e.modified_at, 1_790_000_000_000);
        assert!(e.text.contains("second line"));
        let json = serde_json::to_string(cx).unwrap();
        assert!(!json.contains(&base.to_string_lossy().into_owned()));

        // Counters for all projects in one pass.
        let load = load_codex_for_scan(&codex);
        let out = scan_project(&job, &base.join("no-claude"), &load);
        assert_eq!(out.summary.as_ref().unwrap().count, 1);

        // The databases are untouched: same bytes before and after.
        let before = fs::read(codex.join("memories_1.sqlite")).unwrap();
        let _ = read_project(
            &ProjectJob {
                id: "p".into(),
                root: root.to_string_lossy().into_owned(),
                cwds: vec![],
            },
            &base.join("x"),
            &codex,
        );
        assert_eq!(before, fs::read(codex.join("memories_1.sqlite")).unwrap());
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn codex_is_readable_while_another_process_writes() {
        let base = tmp("codex-write");
        let root = base.join("atlas");
        fs::create_dir_all(root.join(".git")).unwrap();
        let codex = base.join("codex");
        codex_fixture(&codex, &root.to_string_lossy(), &root.to_string_lossy());
        // Codex keeps a writer open, in WAL mode, with an uncommitted transaction.
        let writer = Connection::open(codex.join("memories_1.sqlite")).unwrap();
        writer.pragma_update(None, "journal_mode", "WAL").unwrap();
        writer.execute_batch("BEGIN IMMEDIATE; UPDATE stage1_outputs SET raw_memory = 'pending' WHERE thread_id = 't-a';").unwrap();
        let job = ProjectJob {
            id: "p".into(),
            root: root.to_string_lossy().into_owned(),
            cwds: vec![],
        };
        let started = std::time::Instant::now();
        let all = read_project(&job, &base.join("x"), &codex);
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "never waits on the writer"
        );
        assert_eq!(all[1].status, MemoryProviderStatus::Ok);
        let a = all[1]
            .entries
            .iter()
            .find(|e| e.origin.thread_id.as_deref() == Some("t-a"))
            .unwrap();
        assert!(
            a.text.starts_with("Memory text of t-a"),
            "the reader sees the committed state, not the pending one"
        );
        // And the writer is not blocked by the reader.
        writer.execute_batch("COMMIT").unwrap();
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn codex_schema_changes_degrade_cleanly() {
        let base = tmp("codex-schema");
        let codex = base.join("codex");
        fs::create_dir_all(&codex).unwrap();
        let mem = Connection::open(codex.join("memories_1.sqlite")).unwrap();
        mem.execute_batch("CREATE TABLE stage1_outputs (id INTEGER PRIMARY KEY, body TEXT);")
            .unwrap();
        drop(mem);
        let job = ProjectJob {
            id: "p".into(),
            root: "/nowhere/p".into(),
            cwds: vec![],
        };
        let all = read_project(&job, &base.join("x"), &codex);
        assert_eq!(all[1].status, MemoryProviderStatus::UnsupportedFormat);
        // Not a database at all.
        fs::write(
            codex.join("memories_1.sqlite"),
            "this is not sqlite at all, just text",
        )
        .unwrap();
        let all = read_project(&job, &base.join("x"), &codex);
        assert_eq!(all[1].status, MemoryProviderStatus::UnsupportedFormat);
        // No Codex on the machine.
        let all = read_project(&job, &base.join("x"), &base.join("absent"));
        assert_eq!(all[1].status, MemoryProviderStatus::NotInstalled);
        // Codex there, no memory database yet: empty, not an error.
        fs::remove_file(codex.join("memories_1.sqlite")).unwrap();
        let all = read_project(&job, &base.join("x"), &codex);
        assert_eq!(
            (all[1].status, all[1].entries.len()),
            (MemoryProviderStatus::Ok, 0)
        );
        let _ = fs::remove_dir_all(&base);
    }
}
