use super::names::clean_names;
use super::wishes::{clean_wishes, take_over};
use super::{clean_body, triggers};
use crate::ingest::{Agent, parent_session};
use crate::store::LATEST_TIME;
use crate::suggested::clean_suggested;
use crate::{rollout, secrets, usage};
use rusqlite::{Connection, OptionalExtension, Result, Transaction, TransactionBehavior, params};
use std::path::Path;

/// Adds the columns that graphs made by the first version lack. Without a hash, every transcript is read again.
/// Also takes out times that are too far ahead, from before they were refused or from a clock that was corrected.
pub(super) fn upgrade(conn: &mut Connection) -> Result<()> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    if lacks(&tx, "edge", "at")? {
        // No later than the last activity at either end.
        tx.execute_batch(
            "ALTER TABLE edge ADD COLUMN at TEXT NOT NULL DEFAULT '';
             UPDATE edge SET at = min(coalesce((SELECT at FROM node WHERE id = src), ''), coalesce((SELECT at FROM node WHERE id = dst), ''));",
        )?;
    }
    // Finds the latest message of a session without reading all. Takes about 8 seconds, once, for 900,000 messages.
    tx.execute_batch("CREATE INDEX IF NOT EXISTS edge_dst_at ON edge(dst, rel, at); DROP INDEX IF EXISTS edge_dst;")?;
    if !tx.query_row(
        "SELECT EXISTS (SELECT 1 FROM sqlite_master WHERE name = 'search_ai' AND instr(sql, 'indexed_to'))",
        [],
        |r| r.get(0),
    )? {
        tx.execute_batch(&triggers())?;
    }
    if lacks(&tx, "source", "hash")? {
        tx.execute_batch(
            "ALTER TABLE source ADD COLUMN size INTEGER NOT NULL DEFAULT -1;
             ALTER TABLE source ADD COLUMN modified INTEGER NOT NULL DEFAULT 0;
             ALTER TABLE source ADD COLUMN hash INTEGER NOT NULL DEFAULT 0;
             ALTER TABLE source ADD COLUMN calls TEXT NOT NULL DEFAULT '';",
        )?;
    }
    if lacks(&tx, "source", "used")? {
        // Empty, so the reader looks for the model once in the end of each transcript, without reading all of it again.
        tx.execute_batch("ALTER TABLE source ADD COLUMN used TEXT")?;
    }
    if lacks(&tx, "source", "noted")? {
        tx.execute_batch("ALTER TABLE source ADD COLUMN noted INTEGER NOT NULL DEFAULT 0")?;
    }
    if lacks(&tx, "source", "worktree")? {
        // Only Claude Code moves, and without `used` the end of its transcripts is read once more.
        tx.execute_batch(
            "ALTER TABLE source ADD COLUMN worktree TEXT NOT NULL DEFAULT '';
             UPDATE source SET used = NULL WHERE path LIKE '%.jsonl' AND path NOT LIKE '%rollout-%';",
        )?;
    }
    if lacks(&tx, "source", "counted")? {
        tx.execute_batch("ALTER TABLE source ADD COLUMN counted INTEGER NOT NULL DEFAULT 0")?;
    }
    // The table comes after this when it is new.
    if !lacks(&tx, "turn", "session")? && lacks(&tx, "turn", "said")? {
        tx.execute_batch("ALTER TABLE turn ADD COLUMN said TEXT")?;
    }
    if !lacks(&tx, "turn", "session")? && lacks(&tx, "turn", "error")? {
        tx.execute_batch("ALTER TABLE turn ADD COLUMN error TEXT")?;
    }
    if lacks(&tx, "usage", "hour")? {
        // Every transcript is counted once more, because the price of an answer depends on more than was kept of it.
        tx.execute_batch(usage::PRICED)?;
        tx.execute_batch("UPDATE source SET counted = 0")?;
    }
    tx.execute_batch("CREATE INDEX IF NOT EXISTS source_waiting ON source(modified) WHERE counted = 0")?;
    if tx.execute("INSERT OR IGNORE INTO meta VALUES ('pictures', '1')", [])? > 0 {
        // From before pictures counted: looked for once in each session that somebody opens, see `steps::unnoted`.
        tx.execute_batch("UPDATE source SET noted = 0")?;
    }
    if tx.execute("INSERT OR IGNORE INTO meta VALUES ('person_names', '1')", [])? > 0 {
        // Claude Code repeats the names of a session at its end. Without a size, that end is looked at once more.
        tx.execute_batch("UPDATE source SET size = -1 WHERE path LIKE '%.jsonl' AND path NOT LIKE '%rollout-%' AND path NOT LIKE '%subagents%'")?;
    }
    if tx.execute("INSERT OR IGNORE INTO meta VALUES ('codex_agents', '1')", [])? > 0 {
        rollout::forget_archived(&tx)?;
    }
    if tx.execute("INSERT OR IGNORE INTO meta VALUES ('copilot_agents', '1')", [])? > 0 {
        // The words of these sub-agents were left out. Copilot and Kiro tell of them in the transcript of the session.
        tx.execute_batch(
            "UPDATE source SET size = -1, hash = 0 WHERE path LIKE '%events.jsonl' OR path LIKE '%messages.jsonl' OR path LIKE '%sub-executions%'
               OR (path LIKE '%agent-transcripts%' AND path LIKE '%subagents%')",
        )?;
    }
    if tx.execute("INSERT OR IGNORE INTO meta VALUES ('relocated', '1')", [])? > 0 {
        reread_moved(&tx)?;
    }
    // Both have the transcripts of Claude Code read again: for what other sessions wrote, and for the tasks
    // that a session suggested, without what the app wrote.
    if tx
        .execute("INSERT OR IGNORE INTO meta VALUES ('letters', '1'), ('host_rows', '1'), ('app_sessions', '1')", [])?
        > 0
    {
        tx.execute_batch("UPDATE source SET size = -1, hash = 0 WHERE path LIKE '%.jsonl' AND path NOT LIKE '%rollout-%' AND path NOT LIKE '%subagents%'")?;
    }
    if tx.execute("INSERT OR IGNORE INTO meta VALUES ('session_folders', '1')", [])? > 0 {
        // Nobody knew the folder of these. Without a size only their end is looked at once more, not all of it.
        tx.execute_batch("UPDATE source SET size = -1 WHERE cwd = '' AND (path LIKE '%agent-transcripts%' OR path LIKE '%transcript.jsonl' OR path LIKE '%transcript_full.jsonl')")?;
    }
    tx.execute_batch("DROP INDEX IF EXISTS node_session_scan")?; // It lacked the model.
    upgrade_follow_ups(&tx)?;
    take_over(&tx)?;
    let ahead = format!("kind IN ('session', 'message', 'commit', 'project', 'file') AND at >= {LATEST_TIME}");
    if tx.query_row(&format!("SELECT EXISTS (SELECT 1 FROM node WHERE {ahead})"), [], |r| r.get(0))? {
        tx.execute_batch(&format!(
            "UPDATE edge SET at = '' WHERE at >= {LATEST_TIME};
             UPDATE node SET at = iif(kind = 'session',
               coalesce((SELECT max(at) FROM edge WHERE dst = node.id AND rel = 'said_in'), ''), '') WHERE {ahead};"
        ))?;
    }
    tx.commit()
}

/// The messaging crate makes this table with the first follow-up.
fn upgrade_follow_ups(tx: &Transaction) -> Result<()> {
    if !lacks(tx, "question", "id")? && lacks(tx, "question", "act")? {
        tx.execute_batch("ALTER TABLE question ADD COLUMN act TEXT")?;
    }
    if lacks(tx, "follow_up", "id")? {
        return Ok(());
    }
    let lacks = |column| lacks(tx, "follow_up", column);
    for (column, kind) in [
        ("sender", "TEXT"),
        ("key", "TEXT"),
        ("place", "INTEGER"),
        ("arrived", "TEXT"),
        ("choice", "TEXT"),
        ("told", "TEXT"),
        ("ended", "TEXT"),
        ("back", "INTEGER"),
        ("led", "INTEGER"),
        ("began", "INTEGER"),
        ("wish", "INTEGER"),
        ("login", "INTEGER"),
        ("names", "TEXT"),
        ("named", "INTEGER"),
        ("stopped", "INTEGER"),
        ("node", "INTEGER"),
    ] {
        if lacks(column)? {
            tx.execute_batch(&format!("ALTER TABLE follow_up ADD COLUMN {column} {kind}"))?;
        }
    }
    // Each message that is deleted looks for the rows linked to it, see `follow_up_node_gone` in messaging. Not in its
    // schema, which also runs on a table of the first version.
    tx.execute_batch("CREATE INDEX IF NOT EXISTS follow_up_node ON follow_up(node) WHERE node IS NOT NULL")?;
    if lacks("request")? {
        tx.execute_batch(
            "ALTER TABLE follow_up ADD COLUMN computer TEXT; ALTER TABLE follow_up ADD COLUMN request TEXT;
             ALTER TABLE follow_up ADD COLUMN at INTEGER;",
        )?;
    }
    if lacks("again")? {
        tx.execute_batch(
            "ALTER TABLE follow_up ADD COLUMN held INTEGER; ALTER TABLE follow_up ADD COLUMN now INTEGER; ALTER TABLE follow_up ADD COLUMN again INTEGER;
             UPDATE follow_up AS f SET again = (SELECT max(id) FROM follow_up e WHERE e.session = f.session AND e.text = f.text AND e.id < f.id AND e.status LIKE 'failed%');",
        )?;
    }
    if lacks("noted")? {
        // What happened before there was a log is no news for it.
        tx.execute_batch(
            "ALTER TABLE follow_up ADD COLUMN noted TEXT;
             UPDATE follow_up SET noted = CASE WHEN status LIKE 'failed%' THEN 'failed' WHEN status = 'given' THEN 'sending' ELSE status END;",
        )?;
    }
    if lacks("thread")? {
        // Work from before both sides could write.
        tx.execute_batch(
            "ALTER TABLE follow_up ADD COLUMN thread TEXT; ALTER TABLE follow_up ADD COLUMN mark TEXT;
             UPDATE follow_up SET thread = 'tell:' || id, mark = 'tell:' || id
             WHERE told IS NOT NULL AND told NOT LIKE 'tell:%' AND sender IS NULL AND again IS NULL;",
        )?;
    }
    Ok(())
}

fn lacks(tx: &Transaction, table: &str, column: &str) -> Result<bool> {
    tx.query_row("SELECT count(*) = 0 FROM pragma_table_info(?1) WHERE name = ?2", [table, column], |r| r.get(0))
}

/// Also wipes the old text from the file.
pub(super) fn clean_again(conn: &mut Connection) -> Result<()> {
    let rules: Option<String> =
        conn.query_row("SELECT value FROM meta WHERE key = 'secret_rules'", [], |r| r.get(0)).optional()?;
    if rules.and_then(|r| r.parse().ok()).unwrap_or(0) >= secrets::RULES {
        return Ok(());
    }
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    {
        let mut rows = tx.prepare("SELECT rowid, label, body FROM node")?;
        let mut update = tx.prepare("UPDATE node SET label = ?2, body = ?3 WHERE rowid = ?1")?;
        let mut rows = rows.query([])?;
        let mut changed = Vec::new();
        while let Some(row) = rows.next()? {
            let (id, label, body): (i64, String, String) = (row.get(0)?, row.get(1)?, row.get(2)?);
            let clean = (secrets::clean(&label), clean_body(&body));
            if clean != (label, body) {
                changed.push((id, clean));
            }
        }
        for (id, (label, body)) in changed {
            update.execute(params![id, label, body])?;
        }
        let mut titles = tx.prepare("SELECT path, title FROM source")?;
        let titles =
            titles.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<Vec<(String, String)>>>()?;
        for (path, title) in titles {
            tx.execute("UPDATE source SET title = ?2 WHERE path = ?1", [path, secrets::clean(&title)])?;
        }
        tx.execute("DELETE FROM shown", [])?;
        clean_names(&tx)?; // After the titles: the old ones have come into it.
        clean_wishes(&tx)?;
        clean_suggested(&tx)?;
        let mut thoughts = tx.prepare("SELECT rowid, title FROM thought WHERE title <> ''")?;
        let thoughts =
            thoughts.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<Vec<(i64, String)>>>()?;
        for (id, title) in thoughts {
            tx.execute("UPDATE thought SET title = ?2 WHERE rowid = ?1", params![id, secrets::clean(&title)])?;
        }
    }
    // The search index keeps removed words until it is rebuilt. That takes in every node, also those of sub-agents.
    tx.execute_batch(
        "INSERT INTO node_fts(node_fts) VALUES ('rebuild');
         INSERT INTO node_fts(node_fts, rowid, label, body)
           SELECT 'delete', rowid, label, body FROM node WHERE kind IN ('subagent', 'submessage');",
    )?;
    tx.commit()?;
    // Free pages and the write-ahead log still hold the old text. If another program keeps the log
    // open, the graph is already clean to read, and the next start tries the wipe again.
    conn.execute_batch("VACUUM")?;
    let busy: bool = conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |r| r.get(0))?;
    if !busy {
        conn.execute(
            "INSERT INTO meta VALUES ('secret_rules', ?1) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            [secrets::RULES.to_string()],
        )?;
    }
    Ok(())
}

/// Has the transcripts of Claude Code read again that lie in the folder of another place than the one noted. It names
/// that folder after the place, with a `-` for everything but letters and digits.
fn reread_moved(tx: &Transaction) -> Result<()> {
    let mut all = tx.prepare("SELECT path, cwd FROM source WHERE path LIKE '%.jsonl' AND cwd <> ''")?;
    let all = all.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<Vec<(String, String)>>>()?;
    for (path, cwd) in all {
        let named = cwd.replace(|c: char| !c.is_ascii_alphanumeric(), "-");
        let its =
            Path::new(&path).parent().and_then(Path::file_name).is_some_and(|folder| folder.to_string_lossy() == named);
        if Agent::of_source(&path) == Agent::Claude && parent_session(Path::new(&path)).is_none() && !its {
            tx.execute("UPDATE source SET size = -1, hash = 0 WHERE path = ?1", [path])?;
        }
    }
    Ok(())
}
