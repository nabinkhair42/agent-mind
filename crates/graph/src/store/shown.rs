//! What the list of sessions told of each one when it was last read, so that it is there at once after the next start.

use super::Store;
use rusqlite::Result;

/// Private to this computer, like `source`. `at` is the last activity of the session then, and only the engine reads `what`.
pub(super) const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS shown(session TEXT PRIMARY KEY, at TEXT NOT NULL, what TEXT NOT NULL) WITHOUT ROWID;
CREATE TRIGGER IF NOT EXISTS shown_ad AFTER DELETE ON node WHEN old.kind = 'session' BEGIN
  DELETE FROM shown WHERE session = old.id;
END;
";

impl Store {
    /// The session, the time and what was told of each.
    pub fn shown(&self) -> Result<Vec<(String, String, String)>> {
        self.conn
            .prepare_cached("SELECT session, at, what FROM shown")?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect()
    }

    pub fn note_shown<'a>(&self, all: impl Iterator<Item = (&'a str, &'a str, String)>) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        // Nothing of a session that was deleted meanwhile.
        let sql = "INSERT OR REPLACE INTO shown SELECT ?1, ?2, ?3 WHERE EXISTS (SELECT 1 FROM node WHERE id = ?1)";
        for (session, at, what) in all {
            tx.prepare_cached(sql)?.execute([session, at, &what])?;
        }
        tx.commit()
    }
}
