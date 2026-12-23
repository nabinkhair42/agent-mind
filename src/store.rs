//! The knowledge graph: nodes and edges in SQLite, with full-text search.

use crate::secrets;
use rusqlite::{Connection, OptionalExtension, Result, Transaction, TransactionBehavior, params};
use std::path::Path;

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS node(
  rowid INTEGER PRIMARY KEY,
  id TEXT NOT NULL UNIQUE,
  kind TEXT NOT NULL,
  label TEXT NOT NULL,
  body TEXT NOT NULL,
  at TEXT NOT NULL);
CREATE INDEX IF NOT EXISTS node_kind_at ON node(kind, at);
CREATE TABLE IF NOT EXISTS edge(
  src TEXT NOT NULL, rel TEXT NOT NULL, dst TEXT NOT NULL, at TEXT NOT NULL DEFAULT '',
  PRIMARY KEY(src, rel, dst)) WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS edge_dst ON edge(dst, rel, src);
CREATE TABLE IF NOT EXISTS source(
  path TEXT PRIMARY KEY, offset INTEGER NOT NULL, session TEXT NOT NULL,
  cwd TEXT NOT NULL, title TEXT NOT NULL, custom_title INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS meta(key TEXT PRIMARY KEY, value TEXT NOT NULL);
CREATE VIRTUAL TABLE IF NOT EXISTS node_fts USING fts5(
  label, body, content='node', content_rowid='rowid', tokenize='porter unicode61');
CREATE TRIGGER IF NOT EXISTS node_ai AFTER INSERT ON node BEGIN
  INSERT INTO node_fts(rowid, label, body) VALUES (new.rowid, new.label, new.body);
END;
CREATE TRIGGER IF NOT EXISTS node_ad AFTER DELETE ON node BEGIN
  INSERT INTO node_fts(node_fts, rowid, label, body) VALUES ('delete', old.rowid, old.label, old.body);
END;
CREATE TRIGGER IF NOT EXISTS node_au AFTER UPDATE OF label, body ON node
WHEN old.label <> new.label OR old.body <> new.body BEGIN
  INSERT INTO node_fts(node_fts, rowid, label, body) VALUES ('delete', old.rowid, old.label, old.body);
  INSERT INTO node_fts(rowid, label, body) VALUES (new.rowid, new.label, new.body);
END;
";

/// How far one transcript file has been read, and what we know about its session.
#[derive(Default, Clone)]
pub struct Source {
    pub offset: u64,
    pub session: String,
    pub cwd: String,
    pub title: String,
    pub custom_title: bool,
}

pub struct Store {
    pub conn: Connection,
}

impl Store {
    pub fn open(path: &Path) -> Result<Self> {
        let mut conn = Connection::open(path)?;
        conn.busy_timeout(std::time::Duration::from_secs(30))?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        conn.execute_batch(SCHEMA)?;
        date_edges(&mut conn)?;
        clean_again(&mut conn)?;
        Ok(Self { conn })
    }

    /// What happened in the last `hours`, grouped by session. `project` matches part of its name.
    pub fn recent(&self, project: &str, hours: u32) -> Result<String> {
        let mut sessions = self.conn.prepare(
            "SELECT s.id, s.label, s.at, p.label FROM node s
             JOIN edge e ON e.src = s.id AND e.rel = 'in' JOIN node p ON p.id = e.dst
             WHERE s.kind = 'session' AND instr(lower(p.label), lower(?1)) > 0
               AND s.at >= strftime('%Y-%m-%dT%H:%M:%fZ', 'now', ?2)
             ORDER BY s.at DESC LIMIT 40",
        )?;
        let rows = sessions.query_map(params![project, format!("-{hours} hours")], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
            ))
        })?;
        let mut out = String::new();
        for row in rows {
            let (id, title, at, project) = row?;
            out += &format!("## {title}\nproject: {project}\nlast active: {at}\nsession: {id}\n");
            let commits = self.linked(&id, "committed", hours)?;
            if !commits.is_empty() {
                out += &format!("commits:\n- {}\n", commits.join("\n- "));
            }
            let files = self.linked(&id, "edited", hours)?;
            if !files.is_empty() {
                out += &format!("files edited: {}\n", files.join(", "));
            }
            let last: Option<String> = self
                .conn
                .query_row(
                    "SELECT n.body FROM edge e JOIN node n ON n.id = e.src
                     WHERE e.dst = ?1 AND e.rel = 'said_in' AND n.label = 'assistant'
                     ORDER BY n.at DESC, n.rowid DESC LIMIT 1",
                    [&id],
                    |r| r.get(0),
                )
                .optional()?;
            if let Some(last) = last {
                out += &format!("last message: {}\n", clip(&last, 800));
            }
            out.push('\n');
        }
        Ok(or_nothing(out))
    }

    fn linked(&self, session: &str, rel: &str, hours: u32) -> Result<Vec<String>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT n.label FROM edge e JOIN node n ON n.id = e.dst WHERE e.src = ?1 AND e.rel = ?2
               AND n.at >= strftime('%Y-%m-%dT%H:%M:%fZ', 'now', ?3)
             ORDER BY n.at DESC LIMIT 25",
        )?;
        stmt.query_map(params![session, rel, format!("-{hours} hours")], |r| r.get(0))?
            .collect()
    }

    pub fn search(&self, query: &str, project: &str) -> Result<String> {
        // Quote each word so user text is never read as FTS syntax; bm25 ranks fuller matches first.
        let terms: Vec<String> = query
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty())
            .map(|w| format!("\"{w}\""))
            .collect();
        if terms.is_empty() {
            return Ok(or_nothing(String::new()));
        }
        let mut stmt = self.conn.prepare(
            "SELECT n.kind, n.label, n.body, n.at, s.id, s.label, p.label
             FROM node_fts f JOIN node n ON n.rowid = f.rowid
             JOIN edge e ON (e.src = n.id AND e.rel = 'said_in') OR (e.dst = n.id AND e.rel IN ('committed', 'edited'))
             JOIN node s ON s.id = CASE e.rel WHEN 'said_in' THEN e.dst ELSE e.src END
             JOIN edge ep ON ep.src = s.id AND ep.rel = 'in' JOIN node p ON p.id = ep.dst
             WHERE node_fts MATCH ?1 AND instr(lower(p.label), lower(?2)) > 0
             ORDER BY bm25(node_fts), n.at DESC LIMIT 12",
        )?;
        let rows = stmt.query_map(params![terms.join(" OR "), project], |r| {
            let (kind, label, body): (String, String, String) = (r.get(0)?, r.get(1)?, r.get(2)?);
            let (at, id, title, project): (String, String, String, String) =
                (r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?);
            let text = if kind == "message" { format!("{label}: {}", clip(&body, 700)) } else { format!("{kind}: {label}") };
            Ok(format!("## {title}\nproject: {project}\nat: {at}\nsession: {id}\n{text}\n\n"))
        })?;
        Ok(or_nothing(rows.collect::<Result<String>>()?))
    }

    /// The last `limit` messages of one session, oldest first.
    pub fn session(&self, id: &str, limit: u32) -> Result<String> {
        let mut stmt = self.conn.prepare(
            "SELECT * FROM (SELECT n.at, n.label, n.body, n.rowid FROM edge e JOIN node n ON n.id = e.src
             WHERE e.dst = ?1 AND e.rel = 'said_in' ORDER BY n.at DESC, n.rowid DESC LIMIT ?2)
             ORDER BY 1, 4",
        )?;
        let rows = stmt.query_map(params![id, limit], |r| {
            Ok(format!("[{}] {}: {}\n\n", r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?))
        })?;
        Ok(or_nothing(rows.collect::<Result<String>>()?))
    }
}

pub fn load_source(tx: &Transaction, path: &str) -> Result<Source> {
    Ok(tx
        .query_row(
            "SELECT offset, session, cwd, title, custom_title FROM source WHERE path = ?1",
            [path],
            |r| {
                Ok(Source {
                    offset: r.get::<_, i64>(0)? as u64,
                    session: r.get(1)?,
                    cwd: r.get(2)?,
                    title: r.get(3)?,
                    custom_title: r.get(4)?,
                })
            },
        )
        .optional()?
        .unwrap_or_default())
}

pub fn save_source(tx: &Transaction, path: &str, s: &Source) -> Result<()> {
    tx.execute(
        "INSERT OR REPLACE INTO source VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![path, s.offset as i64, s.session, s.cwd, s.title, s.custom_title],
    )?;
    Ok(())
}

/// Longest text kept for one node, in characters.
const BODY: usize = 8000;

/// The only way a node is written, so secrets are removed here, also from what other computers send.
/// The id is stored as it is: callers must not build one from text that can hold a secret.
pub fn put_node(tx: &Transaction, id: &str, kind: &str, label: &str, body: &str, at: &str) -> Result<()> {
    let (label, body) = (secrets::clean(label), clean_body(body));
    tx.prepare_cached(
        "INSERT INTO node(id, kind, label, body, at) VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT(id) DO UPDATE SET label = excluded.label, body = excluded.body, at = max(at, excluded.at)
         WHERE label <> excluded.label OR body <> excluded.body OR at < excluded.at",
    )?
    .execute(params![id, kind, label, body, at])?;
    Ok(())
}

/// Cleans before cutting, because half a secret is no longer recognizable.
fn clean_body(body: &str) -> String {
    let mut start = body;
    if let Some((cut, _)) = body.char_indices().nth(8 * BODY) {
        start = &body[..cut];
        start = start.rfind(char::is_whitespace).map_or("", |space| &start[..space]);
    }
    clip(&secrets::clean(start), BODY)
}

/// `at` is when this happened between these two nodes, which can be long before either was last active.
pub fn put_edge(tx: &Transaction, src: &str, rel: &str, dst: &str, at: &str) -> Result<()> {
    tx.prepare_cached(
        "INSERT INTO edge(src, rel, dst, at) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT(src, rel, dst) DO UPDATE SET at = excluded.at WHERE at < excluded.at",
    )?
    .execute([src, rel, dst, at])?;
    Ok(())
}

/// Graphs made before edges had a time: no later than the last activity at either end.
fn date_edges(conn: &mut Connection) -> Result<()> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    if !tx.query_row("SELECT count(*) FROM pragma_table_info('edge') WHERE name = 'at'", [], |r| r.get(0))? {
        tx.execute_batch(
            "ALTER TABLE edge ADD COLUMN at TEXT NOT NULL DEFAULT '';
             UPDATE edge SET at = min(coalesce((SELECT at FROM node WHERE id = src), ''), coalesce((SELECT at FROM node WHERE id = dst), ''));",
        )?;
    }
    tx.commit()
}

/// Cleans a graph that an older set of rules cleaned, and wipes the old text from the file.
fn clean_again(conn: &mut Connection) -> Result<()> {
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
        let titles = titles.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<Vec<(String, String)>>>()?;
        for (path, title) in titles {
            tx.execute("UPDATE source SET title = ?2 WHERE path = ?1", [path, secrets::clean(&title)])?;
        }
    }
    // The search index keeps removed words until it is rebuilt.
    tx.execute("INSERT INTO node_fts(node_fts) VALUES ('rebuild')", [])?;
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

pub fn clip(s: &str, max: usize) -> String {
    match s.char_indices().nth(max) {
        Some((i, _)) => format!("{}…", &s[..i]),
        None => s.to_string(),
    }
}

fn or_nothing(s: String) -> String {
    if s.is_empty() { "Nothing found.".into() } else { s }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_graph_cleaned_by_older_rules_is_cleaned_again() {
        let dir = std::env::temp_dir().join(format!("agentmind-again-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("t.db");
        {
            let store = Store::open(&path).unwrap();
            for i in 0..200 {
                store
                    .conn
                    .execute("INSERT INTO node(id, kind, label, body, at) VALUES (?1, 'message', 'PASSWORD=zebrafish', 'token=quokka77', '')", [i])
                    .unwrap();
            }
            store.conn.execute("INSERT INTO source(path, offset, session, cwd, title, custom_title) VALUES ('p', 0, 's', '', 'password: zebrafish', 0)", []).unwrap();
            store.conn.execute("UPDATE meta SET value = '0'", []).unwrap();
        }
        let holds = |word: &str| {
            std::fs::read_dir(&dir).unwrap().any(|f| {
                std::fs::read(f.unwrap().path()).unwrap().windows(word.len()).any(|w| w == word.as_bytes())
            })
        };
        assert!(holds("zebrafish") && holds("quokka77"));

        let store = Store::open(&path).unwrap();
        assert!(!holds("zebrafish") && !holds("quokka77"), "the old text must leave the file and its log");
        let hits = |word: &str| -> i64 {
            store.conn.query_row("SELECT count(*) FROM node_fts WHERE node_fts MATCH ?1", [word], |r| r.get(0)).unwrap()
        };
        assert_eq!((hits("quokka77"), hits("removed")), (0, 200));
        drop(store);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn every_node_is_cleaned_before_it_is_cut() {
        let mut store = Store::open(Path::new(":memory:")).unwrap();
        let tx = store.conn.transaction().unwrap();
        let body = format!("{} token=quokka77", "x".repeat(BODY - 10));
        put_node(&tx, "message:a", "message", "password: zebrafish", &body, "").unwrap();
        let (label, body): (String, String) =
            tx.query_row("SELECT label, body FROM node", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
        assert_eq!(label, "password: [secret removed: password]");
        assert!(body.ends_with("x token=[se…"), "{}", &body[BODY - 20..]);
    }
}
