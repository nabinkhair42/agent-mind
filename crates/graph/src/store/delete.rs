//! Takes sessions out of the graph for good. The transcript of a session stays where it is, because it belongs to its agent, so
//! the graph remembers the id and the reader leaves that session out from then on.

use super::Store;
use crate::steps;
use rusqlite::{Connection, Result, Transaction, TransactionBehavior};

/// Whether the person deleted this session here. `session` is the agent's own id.
pub fn is_deleted(conn: &Connection, session: &str) -> Result<bool> {
    conn.prepare_cached("SELECT 1 FROM meta WHERE key = 'deleted:' || ?1")?.exists([session])
}

/// Takes a session out, with its sub-agents and everything they said. The reader finds it again unless it is noted as deleted.
pub(crate) fn take_out(tx: &Transaction, id: &str) -> Result<()> {
    let session = format!("session:{id}");
    let list =
        |sql: &str, of: &str| tx.prepare_cached(sql)?.query_map([of], |r| r.get(0))?.collect::<Result<Vec<String>>>();
    let mut owners = list("SELECT src FROM edge WHERE dst = ?1 AND rel = 'part_of'", &session)?;
    owners.push(session);
    for owner in &owners {
        for said in list("SELECT src FROM edge WHERE dst = ?1 AND rel = 'said_in'", owner)? {
            tx.prepare_cached("DELETE FROM edge WHERE src = ?1")?.execute([&said])?;
            tx.prepare_cached("DELETE FROM node WHERE id = ?1")?.execute([&said])?;
        }
        let named = list("SELECT dst FROM edge WHERE src = ?1 AND rel IN ('in', 'edited', 'committed')", owner)?;
        tx.execute("DELETE FROM edge WHERE src = ?1 OR dst = ?1", [owner])?;
        tx.execute("DELETE FROM node WHERE id = ?1", [owner])?;
        // Projects, files and commits that no session names any more.
        for named in named {
            tx.prepare_cached("DELETE FROM node WHERE id = ?1 AND NOT EXISTS (SELECT 1 FROM edge WHERE dst = ?1)")?
                .execute([named])?;
        }
        steps::forget(tx, owner)?;
        // A sub-agent of OpenCode or Codex has a source of its own.
        tx.execute("DELETE FROM source WHERE session = ?1", [owner.rsplit(['/', ':']).next().unwrap_or_default()])?;
    }
    tx.execute("DELETE FROM turn WHERE session = ?1", [id])?;
    tx.execute("DELETE FROM context WHERE session = 'session:' || ?1", [id])?;
    Ok(())
}

impl Store {
    /// Deletes sessions of this computer by their agents' own ids. Teammates are told by the rows that are gone, as for every
    /// other row. What the sessions cost stays in the sums: these are numbers without words, and the tokens were used.
    pub fn delete(&mut self, sessions: &[String]) -> Result<()> {
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        for id in sessions {
            tx.execute("INSERT OR REPLACE INTO meta VALUES ('deleted:' || ?1, '1')", [id])?;
            take_out(&tx, id)?;
        }
        tx.commit()
    }
}
