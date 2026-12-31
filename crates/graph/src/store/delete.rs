//! Takes sessions out of the graph for good. The transcript of a session stays where it is, because it belongs to its
//! agent, so the graph remembers the id and the reader leaves that session out from then on.

use super::Store;
use super::wishes::drop_wishes_of;
use crate::steps;
use rusqlite::{Connection, Result, Transaction, TransactionBehavior};

/// `session` is the agent's own id. Also while it is taken out with the rest of its agent, until that agent is switched on
/// again.
pub fn is_deleted(conn: &Connection, session: &str) -> Result<bool> {
    conn.prepare_cached("SELECT 1 FROM meta WHERE key IN ('deleted:' || ?1, 'taken out:' || ?1)")?.exists([session])
}

/// The sessions of `agent` that were taken out can be imported again.
pub fn import_again(conn: &Connection, agent: &str) -> Result<()> {
    conn.execute("DELETE FROM meta WHERE key GLOB 'taken out:*' AND value = ?1", [agent])?;
    Ok(())
}

/// With its sub-agents and everything they said. The reader finds it again unless it is noted as deleted.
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
        for named in named {
            tx.prepare_cached("DELETE FROM node WHERE id = ?1 AND NOT EXISTS (SELECT 1 FROM edge WHERE dst = ?1)")?
                .execute([named])?;
        }
        steps::forget(tx, owner)?;
        // A sub-agent of OpenCode or Codex has a source of its own.
        tx.execute("DELETE FROM source WHERE session = ?1", [owner.rsplit(['/', ':']).next().unwrap_or_default()])?;
    }
    tx.execute("DELETE FROM turn WHERE session = ?1", [id])?;
    tx.execute("DELETE FROM mode_by WHERE owner = 'session:' || ?1", [id])?;
    tx.execute("DELETE FROM context WHERE session = 'session:' || ?1", [id])?;
    Ok(())
}

impl Store {
    /// By their agents' own ids. Teammates are told by the rows that are gone, as for every other row. What the
    /// sessions cost stays in the sums: these are numbers without words, and the tokens were used.
    pub fn delete(&mut self, sessions: &[String]) -> Result<()> {
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        for id in sessions {
            tx.execute("INSERT OR REPLACE INTO meta VALUES ('deleted:' || ?1, '1')", [id])?;
            take_out(&tx, id)?;
        }
        drop_wishes_of(&tx, sessions)?;
        tx.commit()
    }

    /// As `delete`, but only until `agent`, by its name, is switched on again for the import (issue 91). The reader,
    /// which may be in the middle of a look, leaves it out until then.
    pub fn take_out(&mut self, sessions: &[String], agent: &str) -> Result<()> {
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        for id in sessions {
            tx.execute("INSERT OR REPLACE INTO meta VALUES ('taken out:' || ?1, ?2)", [id, agent])?;
            take_out(&tx, id)?;
        }
        drop_wishes_of(&tx, sessions)?;
        tx.commit()
    }
}
