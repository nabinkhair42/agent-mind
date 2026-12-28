//! Kept so that a repeated request of a teammate is carried out once.

use crate::store::Store;
use rusqlite::{OptionalExtension, Result, params};

/// So many requests of one computer are remembered for longer than a week.
pub(super) const KEPT_REQUESTS: i64 = 1000;

impl Store {
    /// Records a request before it is carried out. Returns the earlier reply if it was already seen,
    /// which is empty when we stopped before knowing the outcome.
    pub fn begin_request(&self, peer: &str, id: &str) -> Result<Option<String>> {
        // A clock that was behind makes a request look old once it is put right, so a small number is always kept.
        let old = "DELETE FROM request WHERE peer = ?1 AND at < unixepoch() - 7 * 86400 AND (SELECT count(*) FROM request WHERE peer = ?1) > ?2";
        self.conn.execute(old, params![peer, KEPT_REQUESTS])?;
        if self.conn.execute("INSERT OR IGNORE INTO request(peer, id) VALUES (?1, ?2)", [peer, id])? == 1 {
            return Ok(None);
        }
        self.conn
            .query_row("SELECT coalesce(reply, '') FROM request WHERE peer = ?1 AND id = ?2", [peer, id], |r| r.get(0))
            .map(Some)
    }

    /// None also when it is forgotten.
    pub fn reply(&self, peer: &str, id: &str) -> Result<Option<String>> {
        let sql = "SELECT reply FROM request WHERE peer = ?1 AND id = ?2 AND reply IS NOT NULL";
        self.conn.prepare_cached(sql)?.query_row([peer, id], |r| r.get(0)).optional()
    }

    /// Saves the reply for a repeat of the same request, or forgets a failed one so it can be tried again.
    pub fn end_request(&self, peer: &str, id: &str, reply: Option<&str>) -> Result<()> {
        match reply {
            Some(reply) => {
                self.conn.execute("UPDATE request SET reply = ?3 WHERE peer = ?1 AND id = ?2", [peer, id, reply])?
            }
            None => self.conn.execute("DELETE FROM request WHERE peer = ?1 AND id = ?2", [peer, id])?,
        };
        Ok(())
    }

    pub fn requests(&self, peer: &str) -> Result<i64> {
        self.conn.query_row(
            "SELECT count(*) FROM request WHERE peer = ?1 AND at >= unixepoch() - 7 * 86400",
            [peer],
            |r| r.get(0),
        )
    }
}
