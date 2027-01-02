//! What each connected device gets of this computer: everything, or only the projects that its person chose (ADR 0055).
//! Kept only here, on the computer that shares, by the id that the connection of the device proves.

use crate::store::Store;
use rusqlite::{OptionalExtension, Result, Transaction, TransactionBehavior, params};
use std::collections::BTreeSet;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Shared {
    Everything,
    /// Project node ids, as `project:github.com/acme/shop`.
    Projects(BTreeSet<String>),
}

impl Shared {
    /// What a device gets before its person chose, and whenever the choice cannot be read.
    pub fn nothing() -> Self {
        Self::Projects(BTreeSet::new())
    }

    /// None for everything.
    pub fn projects(&self) -> Option<&BTreeSet<String>> {
        match self {
            Self::Everything => None,
            Self::Projects(ids) => Some(ids),
        }
    }
}

const ALL: &str = "*";

impl Store {
    /// Never fails: what cannot be read gives nothing.
    pub fn shared_with(&self, device: &str) -> Shared {
        let found = self
            .conn
            .prepare_cached("SELECT projects FROM share WHERE computer = ?1")
            .and_then(|mut stmt| stmt.query_row([device], |r| r.get::<_, String>(0)).optional());
        match found {
            Ok(Some(projects)) if projects == ALL => Shared::Everything,
            Ok(Some(projects)) => match serde_json::from_str(&projects) {
                Ok(ids) => Shared::Projects(ids),
                Err(_) => Shared::nothing(),
            },
            _ => Shared::nothing(),
        }
    }

    /// What was sent before stays there (ADR 0004). The rows of a project that the device gets now go once more.
    pub fn share_with(&mut self, device: &str, shared: &Shared) -> Result<()> {
        let before = self.shared_with(device);
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let projects = match shared {
            Shared::Everything => ALL.to_string(),
            Shared::Projects(ids) => serde_json::to_string(ids).unwrap_or_else(|_| "[]".into()),
        };
        tx.execute(
            "INSERT INTO share VALUES (?1, ?2) ON CONFLICT(computer) DO UPDATE SET projects = ?2",
            params![device, projects],
        )?;
        match (before.projects(), shared.projects()) {
            (Some(_), None) => {
                tx.execute_batch(&format!(
                    "DELETE FROM change WHERE {OURS}; INSERT INTO change(id) SELECT id FROM node WHERE {OURS} ORDER BY rowid;"
                ))?;
            }
            (Some(old), Some(new)) => send_again(&tx, &new.difference(old).cloned().collect())?,
            (None, _) => {}
        }
        tx.commit()
    }

    /// The projects of this computer's own sessions, with their names, to choose from.
    pub fn own_projects(&self) -> Result<Vec<(String, String)>> {
        self.conn
            .prepare_cached(
                "SELECT DISTINCT p.id, p.label FROM edge e JOIN node p ON p.id = e.dst
                 WHERE e.rel = 'in' AND e.src GLOB 'session:[^@]*' ORDER BY p.label",
            )?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect()
    }

    /// Whether a session, sub-agent, message or commit of this computer, or a project without a remote, lies in one of
    /// `projects`. What does not exist does not, so the two cannot be told apart.
    pub fn holds(&self, projects: &BTreeSet<String>, id: &str) -> bool {
        holds(&self.conn, projects, id).unwrap_or(false)
    }

    /// Also a session that `device` began itself, by the reply to its request, until the graph puts it into a project with a
    /// remote. A new one stands in no project for a few seconds, and then under its folder until git names the real one,
    /// and a follow-up or a stop meanwhile would fail for good.
    pub fn holds_for(&self, device: &str, projects: &BTreeSet<String>, id: &str) -> bool {
        self.holds(projects, id) || began(&self.conn, device, id).unwrap_or(false)
    }

    /// Whether an agent of this computer worked in the folder, in a session of one of `projects`.
    pub fn holds_folder(&self, projects: &BTreeSet<String>, folder: &str) -> bool {
        let projects = serde_json::to_string(projects).unwrap_or_default();
        let sql =
            "SELECT EXISTS (SELECT 1 FROM source s JOIN edge e ON e.src = 'session:' || s.session AND e.rel = 'in'
                   WHERE s.cwd = ?1 AND s.cwd <> '' AND e.dst IN (SELECT value FROM json_each(?2)))";
        self.conn
            .prepare_cached(sql)
            .and_then(|mut stmt| stmt.query_row([folder, &projects], |r| r.get(0)))
            .unwrap_or(false)
    }
}

const OURS: &str = "(id GLOB 'session:[^@]*' OR id GLOB 'message:[^@]*' OR id GLOB 'commit:[^@]*' OR id GLOB 'project:local/*' OR id GLOB 'subagent:[^@]*' OR id GLOB 'submessage:[^@]*')";

pub(super) fn holds(conn: &rusqlite::Connection, projects: &BTreeSet<String>, id: &str) -> Result<bool> {
    if id.contains(":@") || projects.is_empty() {
        return Ok(false);
    }
    let projects = serde_json::to_string(projects).unwrap_or_default();
    conn.prepare_cached(
        "WITH RECURSIVE up(id) AS (
           SELECT id FROM node WHERE id = ?1
           UNION SELECT e.dst FROM edge e JOIN up ON e.src = up.id WHERE e.rel IN ('said_in', 'part_of')
           UNION SELECT e.src FROM edge e JOIN up ON e.dst = up.id WHERE e.rel = 'committed')
         SELECT EXISTS (
           SELECT 1 FROM up JOIN edge i ON i.src = up.id AND i.rel = 'in'
           WHERE up.id GLOB 'session:[^@]*' AND i.dst IN (SELECT value FROM json_each(?2)))
         OR (?1 GLOB 'project:local/*' AND ?1 IN (SELECT value FROM json_each(?2)) AND EXISTS (SELECT 1 FROM node WHERE id = ?1))",
    )?
    .query_row(params![id, projects], |r| r.get(0))
}

fn began(conn: &rusqlite::Connection, device: &str, id: &str) -> Result<bool> {
    let Some(session) = id.strip_prefix("session:").filter(|session| !session.contains('@')) else { return Ok(false) };
    conn.prepare_cached(
        "SELECT EXISTS (SELECT 1 FROM request WHERE peer = ?1 AND reply = ?2)
         AND NOT EXISTS (SELECT 1 FROM edge WHERE src = ?3 AND rel = 'in' AND dst NOT GLOB 'project:local/*')",
    )?
    .query_row([device, session, id], |r| r.get(0))
}

/// Logs the rows of these projects as changed, so that a device that gets them now catches up. The others get them once
/// more, which changes nothing there.
fn send_again(tx: &Transaction, projects: &BTreeSet<String>) -> Result<()> {
    if projects.is_empty() {
        return Ok(());
    }
    let projects = serde_json::to_string(projects).unwrap_or_default();
    tx.execute("CREATE TEMP TABLE IF NOT EXISTS again(id TEXT PRIMARY KEY, o INTEGER NOT NULL)", [])?;
    tx.execute(
        "WITH s(id) AS (SELECT DISTINCT src FROM edge WHERE rel = 'in' AND src GLOB 'session:[^@]*'
                          AND dst IN (SELECT value FROM json_each(?1))),
              a(id) AS (SELECT src FROM edge WHERE rel = 'part_of' AND dst IN s)
         INSERT OR IGNORE INTO again
           SELECT value, 0 FROM json_each(?1) WHERE value GLOB 'project:local/*' AND value IN (SELECT id FROM node)
           UNION ALL SELECT id, 1 FROM s UNION ALL SELECT id, 2 FROM a
           UNION ALL SELECT dst, 3 FROM edge WHERE rel = 'committed' AND (src IN s OR src IN a)
           UNION ALL SELECT src, 4 FROM edge WHERE rel = 'said_in' AND dst IN s
           UNION ALL SELECT src, 5 FROM edge WHERE rel = 'said_in' AND dst IN a",
        [projects],
    )?;
    tx.execute_batch(
        "DELETE FROM change WHERE id IN (SELECT id FROM again);
         INSERT INTO change(id) SELECT id FROM again ORDER BY o, rowid;
         DROP TABLE temp.again;",
    )
}
