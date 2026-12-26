//! All that a session was ever called. The graph shows one name, but a person speaks of a session by the one they remember.

use super::{Store, before, line};
use crate::secrets::clean;
use rusqlite::{Connection, OptionalExtension, Result, params};
use std::collections::{BTreeMap, HashMap};

/// Private to this computer, like `source`. The triggers keep each name that another one takes the place of.
pub(super) const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS called(session TEXT NOT NULL, name TEXT NOT NULL, PRIMARY KEY(session, name)) WITHOUT ROWID;
CREATE TRIGGER IF NOT EXISTS called_au AFTER UPDATE OF label ON node
WHEN new.kind = 'session' AND old.label <> new.label AND old.label NOT IN ('', 'Untitled session') BEGIN
  INSERT INTO called SELECT old.id, old.label WHERE NOT EXISTS (SELECT 1 FROM called WHERE session = old.id AND name = old.label);
END;
CREATE TRIGGER IF NOT EXISTS called_ad AFTER DELETE ON node WHEN old.kind = 'session' BEGIN
  DELETE FROM called WHERE session = old.id;
END;
";

/// Notes names that a transcript gave its session and that never became its title here.
pub(crate) fn put_names(conn: &Connection, session: &str, names: &[String]) -> Result<()> {
    for name in names.iter().filter(|name| !name.trim().is_empty()) {
        conn.prepare_cached("INSERT OR IGNORE INTO called SELECT id, ?2 FROM node WHERE id = ?1 AND label <> ?2")?
            .execute([session, &clean(name)])?;
    }
    Ok(())
}

/// Takes out what a newer set of rules knows as a secret.
pub(super) fn clean_names(conn: &Connection) -> Result<()> {
    let mut stmt = conn.prepare("SELECT session, name FROM called")?;
    let all = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<Vec<(String, String)>>>()?;
    for (session, name) in all {
        let new = clean(&name);
        if *new != name {
            conn.execute("DELETE FROM called WHERE session = ?1 AND name = ?2", [&session, &name])?;
            conn.execute("INSERT OR IGNORE INTO called VALUES (?1, ?2)", [&session, &*new])?;
        }
    }
    Ok(())
}

impl Store {
    /// The names besides the title: the one that the person gave a session in AgentMind first, then the earlier ones.
    pub(super) fn other_names(&self) -> Result<HashMap<String, Vec<String>>> {
        let mut all: HashMap<String, Vec<String>> =
            self.given().into_iter().map(|(session, name)| (session, vec![name])).collect();
        let mut stmt = self.conn.prepare_cached("SELECT session, name FROM called")?;
        let mut rows = stmt.query([])?;
        while let Some(r) = rows.next()? {
            all.entry(r.get(0)?).or_default().push(r.get(1)?);
        }
        Ok(all)
    }

    /// The window keeps this in a file of its own beside the graph. Without one, or with a broken one, there is nothing.
    fn kept(&self) -> Kept {
        let file = self
            .conn
            .path()
            .filter(|path| !path.is_empty())
            .map(|path| std::path::Path::new(path).with_file_name("sessions.json"));
        file.and_then(|file| serde_json::from_slice(&std::fs::read(file).ok()?).ok()).unwrap_or_default()
    }

    /// Whether a session is one that the person still has before them: not archived, and not gone on in another one.
    pub fn stands(&self, session: &str) -> Result<bool> {
        Ok(!self.kept().archived.contains_key(session) && self.newest(session)? == session)
    }

    pub(super) fn given(&self) -> BTreeMap<String, String> {
        self.kept().names.into_iter().map(|(session, name)| (session, line(&clean(&name), 120))).collect()
    }

    /// The newest session of a chat that went on with another agent, which stands for all of it. `engine::graph::chats` has
    /// the same rule: one in which the person wrote after that stands for itself.
    pub(super) fn newest(&self, session: &str) -> Result<String> {
        let mut now = session.to_string();
        // A circle cannot be, because what goes on begins later. The end is for a graph that is damaged.
        for _ in 0..50 {
            let Some(next) = goes_on_in(&self.conn, &now)? else { break };
            now = next;
        }
        Ok(now)
    }
}

/// What the person did with their sessions, by the id of each.
#[derive(serde::Deserialize, Default)]
#[serde(default)]
struct Kept {
    names: BTreeMap<String, String>,
    archived: BTreeMap<String, i64>,
}

fn goes_on_in(conn: &Connection, session: &str) -> Result<Option<String>> {
    let own = super::own(session);
    // The search knows words only, and `before` decides.
    let quoted = format!("\"session {}\"", own.replace('"', " "));
    let sql = "SELECT e.dst FROM node_fts f JOIN node n ON n.rowid = f.rowid JOIN edge e ON e.src = n.id AND e.rel = 'said_in'
               WHERE node_fts MATCH ?1 AND n.kind = 'message' AND n.label = 'user' AND e.dst <> ?2 ORDER BY e.at DESC LIMIT 50";
    let next =
        conn.prepare_cached(sql)?.query_map([&quoted, session], |r| r.get(0))?.collect::<Result<Vec<String>>>()?;
    let mut latest: Option<(String, String)> = None;
    for id in next {
        if let Some((_, since)) = before(conn, &id)?.filter(|(earlier, _)| earlier == session) {
            latest = latest.max(Some((since, id)));
        }
    }
    let Some((since, id)) = latest else { return Ok(None) };
    let wrote = "SELECT 1 FROM edge e JOIN node n ON n.id = e.src WHERE e.dst = ?1 AND e.rel = 'said_in' AND e.at > ?2 AND n.label = 'user' LIMIT 1";
    let wrote = conn.prepare_cached(wrote)?.query_row(params![session, since], |_| Ok(())).optional()?.is_some();
    Ok((!wrote).then_some(id))
}
