//! The knowledge graph: nodes and edges in SQLite, with full-text search.

use rusqlite::{Connection, OptionalExtension, Result, Transaction, params};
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
  src TEXT NOT NULL, rel TEXT NOT NULL, dst TEXT NOT NULL,
  PRIMARY KEY(src, rel, dst)) WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS edge_dst ON edge(dst, rel, src);
CREATE TABLE IF NOT EXISTS source(
  path TEXT PRIMARY KEY, offset INTEGER NOT NULL, session TEXT NOT NULL,
  cwd TEXT NOT NULL, title TEXT NOT NULL, custom_title INTEGER NOT NULL);
CREATE VIRTUAL TABLE IF NOT EXISTS node_fts USING fts5(
  label, body, content='node', content_rowid='rowid', tokenize='porter unicode61');
CREATE TRIGGER IF NOT EXISTS node_ai AFTER INSERT ON node BEGIN
  INSERT INTO node_fts(rowid, label, body) VALUES (new.rowid, new.label, new.body);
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
        let conn = Connection::open(path)?;
        conn.busy_timeout(std::time::Duration::from_secs(30))?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        conn.execute_batch(SCHEMA)?;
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

pub fn put_node(tx: &Transaction, id: &str, kind: &str, label: &str, body: &str, at: &str) -> Result<()> {
    tx.prepare_cached(
        "INSERT INTO node(id, kind, label, body, at) VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT(id) DO UPDATE SET label = excluded.label, body = excluded.body, at = max(at, excluded.at)",
    )?
    .execute(params![id, kind, label, body, at])?;
    Ok(())
}

pub fn put_edge(tx: &Transaction, src: &str, rel: &str, dst: &str) -> Result<()> {
    tx.prepare_cached("INSERT OR IGNORE INTO edge VALUES (?1, ?2, ?3)")?.execute([src, rel, dst])?;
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
