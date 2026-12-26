//! Opening the database: the data folder's checks, SQLite hardening (F37), the comparison with the expected schema, a suspect
//! file set aside. Also the database's identity kept in `meta` (stream, salt, `seq` ceiling) and the read-only `Reader`.
use super::messages::page_on;
use super::migrations::{apply_migrations, MIGRATIONS};
use super::search::search_on;
use super::{
    PageRequest, PageResult, Reader, Result, SearchOutcome, SearchRequest, Store, StoreError,
    DB_NAME,
};
use rusqlite::config::DbConfig;
use rusqlite::{Connection, OpenFlags, OptionalExtension};
use shelltown_core::fingerprint::sha256_hex;
use shelltown_core::ids::random_hex;
use std::collections::BTreeSet;
use std::fs;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

fn prepare_dir(dir: &Path) -> Result<()> {
    match fs::symlink_metadata(dir) {
        Ok(meta) => {
            if !meta.is_dir() || meta.uid() != unsafe { libc::getuid() } {
                return Err(StoreError::UnsafeDir);
            }
        }
        Err(_) => fs::create_dir_all(dir)?,
    }
    fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
    exclude_from_backup(dir);
    Ok(())
}

/// Marks the folder as excluded from Time Machine, like `tmutil addexclusion`, without launching a process.
fn exclude_from_backup(path: &Path) {
    use std::os::unix::ffi::OsStrExt;
    // bplist00 of the string "com.apple.backupd".
    const VALUE: &[u8] = b"bplist00_\x10\x11com.apple.backupd\x08\x00\x00\x00\x00\x00\x00\x01\x01\x00\x00\x00\x00\x00\x00\x00\x01\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x1c";
    const NAME: &[u8] = b"com.apple.metadata:com_apple_backup_excludeItem\0";
    let Ok(cpath) = std::ffi::CString::new(path.as_os_str().as_bytes()) else {
        return;
    };
    unsafe {
        libc::setxattr(
            cpath.as_ptr(),
            NAME.as_ptr().cast(),
            VALUE.as_ptr().cast(),
            VALUE.len(),
            0,
            0,
        );
    }
}

fn harden(conn: &Connection) -> Result<()> {
    conn.set_db_config(DbConfig::SQLITE_DBCONFIG_DEFENSIVE, true)?;
    conn.set_db_config(DbConfig::SQLITE_DBCONFIG_TRUSTED_SCHEMA, false)?;
    conn.set_db_config(DbConfig::SQLITE_DBCONFIG_ENABLE_TRIGGER, false)?;
    conn.set_db_config(DbConfig::SQLITE_DBCONFIG_ENABLE_VIEW, false)?;
    conn.set_db_config(DbConfig::SQLITE_DBCONFIG_ENABLE_FTS3_TOKENIZER, false)?;
    conn.set_db_config(DbConfig::SQLITE_DBCONFIG_DQS_DML, false)?;
    conn.set_db_config(DbConfig::SQLITE_DBCONFIG_DQS_DDL, false)?;
    conn.execute_batch(
        "PRAGMA trusted_schema=OFF; PRAGMA foreign_keys=ON; PRAGMA temp_store=MEMORY; PRAGMA secure_delete=ON; PRAGMA cell_size_check=ON; PRAGMA busy_timeout=2000; PRAGMA cache_size=-8000;",
    )?;
    Ok(())
}

type SchemaRow = (String, String, Option<String>);

fn schema_of(conn: &Connection) -> rusqlite::Result<BTreeSet<SchemaRow>> {
    let mut stmt =
        conn.prepare("SELECT type, name, sql FROM sqlite_master WHERE name NOT LIKE 'sqlite_%'")?;
    let rows = stmt.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, Option<String>>(2)?,
        ))
    })?;
    rows.collect()
}

/// The expected schema: that of a fresh database, in this build.
fn pristine_schema() -> &'static BTreeSet<SchemaRow> {
    static PRISTINE: OnceLock<BTreeSet<SchemaRow>> = OnceLock::new();
    PRISTINE.get_or_init(|| {
        let conn = Connection::open_in_memory().expect("in-memory database");
        harden(&conn).expect("hardening");
        apply_migrations(&conn, 0).expect("migrations");
        schema_of(&conn).expect("schema")
    })
}

fn get_meta(conn: &Connection, key: &str) -> rusqlite::Result<Option<String>> {
    conn.query_row("SELECT value FROM meta WHERE key=?1", [key], |r| r.get(0))
        .optional()
}

fn put_meta(conn: &Connection, key: &str, value: &str) -> rusqlite::Result<()> {
    conn.execute("INSERT INTO meta(key, value) VALUES(?1, ?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value", [key, value])?;
    Ok(())
}

/// Why a database is not used: its content is suspect (it is set aside for a fresh one), or the opening failed for a reason that
/// says nothing of the file (busy, locked, disk, rights): then it is kept as it is and the opening fails (issue #142).
enum Refused {
    Suspect,
    Failed(StoreError),
}

impl From<rusqlite::Error> for Refused {
    fn from(e: rusqlite::Error) -> Self {
        use rusqlite::ErrorCode::*;
        match e.sqlite_error_code() {
            Some(
                DatabaseBusy
                | DatabaseLocked
                | SystemIoFailure
                | DiskFull
                | CannotOpen
                | PermissionDenied
                | ReadOnly
                | OutOfMemory
                | FileLockingProtocolFailed,
            ) => Refused::Failed(e.into()),
            _ => Refused::Suspect,
        }
    }
}

impl From<StoreError> for Refused {
    fn from(e: StoreError) -> Self {
        match e {
            StoreError::Sql(e) => e.into(),
            other => Refused::Failed(other),
        }
    }
}

/// Is the database trustworthy? If not, it is not used.
fn try_open(path: &Path) -> std::result::Result<Connection, Refused> {
    let conn = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    harden(&conn)?;
    // A file that is not a database fails here.
    let objects: i64 = conn.query_row(
        "SELECT count(*) FROM sqlite_master WHERE type IN ('trigger','view')",
        [],
        |r| r.get(0),
    )?;
    if objects != 0 {
        return Err(Refused::Suspect);
    }
    let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    if version > MIGRATIONS.len() as i64 {
        return Err(Refused::Suspect);
    }
    apply_migrations(&conn, version)?;
    if schema_of(&conn)? != *pristine_schema() {
        return Err(Refused::Suspect);
    }
    Ok(conn)
}

fn quarantine(path: &Path) -> Result<PathBuf> {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let target = path.with_file_name(format!("{DB_NAME}.suspect-{now}"));
    fs::rename(path, &target)?;
    for suffix in ["-wal", "-shm"] {
        let side = path.with_file_name(format!("{DB_NAME}{suffix}"));
        if side.exists() {
            let _ = fs::rename(
                &side,
                target.with_file_name(format!("{DB_NAME}.suspect-{now}{suffix}")),
            );
        }
    }
    Ok(target)
}

fn create_private_file(path: &Path) -> Result<()> {
    let file = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .mode(0o600)
        .open(path)?;
    file.set_permissions(fs::Permissions::from_mode(0o600))?;
    Ok(())
}

impl Store {
    /// Opens the database of the data folder, or creates a fresh one.
    pub fn open(dir: &Path) -> Result<Store> {
        prepare_dir(dir)?;
        let path = dir.join(DB_NAME);
        create_private_file(&path)?;
        let (conn, quarantined) = match try_open(&path) {
            Ok(conn) => (conn, None),
            Err(Refused::Failed(e)) => return Err(e),
            Err(Refused::Suspect) => {
                let aside = quarantine(&path)?;
                create_private_file(&path)?;
                match try_open(&path) {
                    Ok(conn) => (conn, Some(aside)),
                    Err(Refused::Failed(e)) => return Err(e),
                    Err(Refused::Suspect) => return Err(StoreError::UnsafeDir),
                }
            }
        };
        conn.execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL; PRAGMA journal_size_limit=67108864;")?;
        Self::finish_open(conn, quarantined)
    }

    /// In-memory database: count mode, no write to disk.
    pub fn open_memory() -> Result<Store> {
        let conn = Connection::open_in_memory()?;
        harden(&conn)?;
        apply_migrations(&conn, 0)?;
        Self::finish_open(conn, None)
    }

    fn finish_open(conn: Connection, quarantined: Option<PathBuf>) -> Result<Store> {
        let stream_id = match get_meta(&conn, "stream_id")? {
            Some(v) => v,
            None => {
                let v = format!("str_{}", random_hex(12));
                put_meta(&conn, "stream_id", &v)?;
                v
            }
        };
        let project_salt = match get_meta(&conn, "project_salt")? {
            Some(v) => v,
            None => {
                let v = random_hex(32);
                put_meta(&conn, "project_salt", &v)?;
                v
            }
        };
        let seq_ceiling = get_meta(&conn, "seq_ceiling")?
            .and_then(|v| v.parse().ok())
            .unwrap_or(0);
        Ok(Store {
            conn,
            quarantined,
            stream_id,
            project_salt,
            seq_ceiling,
        })
    }

    /// Direct access, for tests and diagnostics.
    pub fn connection(&self) -> &Connection {
        &self.conn
    }

    /// Where a suspect database was put, if that happened at opening.
    pub fn quarantined(&self) -> Option<&PathBuf> {
        self.quarantined.as_ref()
    }

    /// Checkpoints the WAL into the database.
    pub fn checkpoint(&self) {
        let _ = self.conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE)");
    }

    /// Groups writes into a transaction.
    pub fn batch<R>(&mut self, f: impl FnOnce(&mut Store) -> R) -> R {
        let began = self.conn.execute_batch("BEGIN IMMEDIATE").is_ok();
        let result = f(self);
        if began {
            let _ = self.conn.execute_batch("COMMIT");
        }
        result
    }

    // --- Stream ----------------------------------------------------------------------------------

    /// Event stream: it changes only if the database is recreated.
    pub fn stream_id(&self) -> &str {
        &self.stream_id
    }

    pub fn project_salt(&self) -> &str {
        &self.project_salt
    }

    /// Greatest reserved `seq`. At startup, the engine resumes from there: `seq` never goes back.
    pub fn seq_ceiling(&self) -> u64 {
        self.seq_ceiling
    }

    pub fn reserve_seq(&mut self, ceiling: u64) -> Result<()> {
        put_meta(&self.conn, "seq_ceiling", &ceiling.to_string())?;
        self.seq_ceiling = ceiling;
        Ok(())
    }

    pub fn set_meta(&mut self, key: &str, value: &str) -> Result<()> {
        put_meta(&self.conn, key, value)?;
        Ok(())
    }

    pub fn meta(&self, key: &str) -> Result<Option<String>> {
        Ok(get_meta(&self.conn, key)?)
    }

    pub fn delete_meta(&mut self, key: &str) -> Result<()> {
        self.conn
            .prepare_cached("DELETE FROM meta WHERE key=?1")?
            .execute([key])?;
        Ok(())
    }

    /// Identifier of a project: hashed with the database salt, it does not reveal the path.
    pub fn project_id_for(&self, root: &str) -> String {
        let hash = sha256_hex(format!("{}|{root}", self.project_salt).as_bytes());
        format!("prj_{}", &hash[..24])
    }
}

impl Reader {
    pub fn open(dir: &Path) -> Result<Reader> {
        let conn = Connection::open_with_flags(
            dir.join(DB_NAME),
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        conn.set_db_config(DbConfig::SQLITE_DBCONFIG_DEFENSIVE, true)?;
        conn.set_db_config(DbConfig::SQLITE_DBCONFIG_TRUSTED_SCHEMA, false)?;
        conn.set_db_config(DbConfig::SQLITE_DBCONFIG_ENABLE_TRIGGER, false)?;
        conn.set_db_config(DbConfig::SQLITE_DBCONFIG_ENABLE_VIEW, false)?;
        conn.execute_batch("PRAGMA trusted_schema=OFF; PRAGMA temp_store=MEMORY; PRAGMA busy_timeout=2000; PRAGMA cache_size=-8000; PRAGMA query_only=ON;")?;
        Ok(Reader { conn })
    }

    pub fn connection(&self) -> &Connection {
        &self.conn
    }

    pub fn search(&self, r: &SearchRequest) -> Result<SearchOutcome> {
        search_on(&self.conn, r)
    }

    pub fn page(&self, r: &PageRequest) -> Result<PageResult> {
        page_on(&self.conn, r)
    }
}
