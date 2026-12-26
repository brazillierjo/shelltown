//! The security journal: each line is chained to the previous one by its fingerprint, so that an edit shows (F37).
use super::{to_i64, to_u64, JournalEntry, Result, Store};
use rusqlite::{params, OptionalExtension};
use shelltown_core::fingerprint::sha256_hex;
use shelltown_core::neutralize::mask_secrets;

impl Store {
    /// Adds a line, chained to the previous one by fingerprint: a modification shows (F37).
    pub fn journal(&mut self, entry: &JournalEntry) -> Result<()> {
        let detail = mask_secrets(entry.detail).text;
        let prev: String = self
            .conn
            .prepare_cached("SELECT hash FROM journal ORDER BY id DESC LIMIT 1")?
            .query_row([], |r| r.get(0))
            .optional()?
            .unwrap_or_default();
        let session = entry.session_id.unwrap_or("");
        let hash = journal_hash(&prev, entry.at, entry.kind, entry.code, session, &detail);
        self.conn
            .prepare_cached("INSERT INTO journal(at, kind, code, session_id, detail, prev, hash) VALUES(?1,?2,?3,?4,?5,?6,?7)")?
            .execute(params![to_i64(entry.at), entry.kind, entry.code, entry.session_id, detail, prev, hash])?;
        Ok(())
    }

    /// Verifies the chain. Returns the identifier of the first wrong line, or nothing if all is intact.
    pub fn journal_verify(&self) -> Result<Option<i64>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, at, kind, code, session_id, detail, prev, hash FROM journal ORDER BY id",
        )?;
        let mut rows = stmt.query([])?;
        let mut previous = String::new();
        while let Some(row) = rows.next()? {
            let id: i64 = row.get(0)?;
            let at: i64 = row.get(1)?;
            let kind: String = row.get(2)?;
            let code: String = row.get(3)?;
            let session: Option<String> = row.get(4)?;
            let detail: String = row.get(5)?;
            let prev: String = row.get(6)?;
            let hash: String = row.get(7)?;
            if prev != previous
                || hash
                    != journal_hash(
                        &prev,
                        to_u64(at),
                        &kind,
                        &code,
                        session.as_deref().unwrap_or(""),
                        &detail,
                    )
            {
                return Ok(Some(id));
            }
            previous = hash;
        }
        Ok(None)
    }
}

fn journal_hash(
    prev: &str,
    at: u64,
    kind: &str,
    code: &str,
    session: &str,
    detail: &str,
) -> String {
    sha256_hex(
        format!("{prev}\u{1f}{at}\u{1f}{kind}\u{1f}{code}\u{1f}{session}\u{1f}{detail}").as_bytes(),
    )
}
