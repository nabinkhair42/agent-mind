use super::{Kind, Step, chain};
use rusqlite::{Connection, Result};
use std::collections::HashSet;

#[derive(Clone, PartialEq, Debug)]
pub struct Commit {
    pub hash: String,
    pub message: String,
    /// In local time as `2026-01-31 14:05`, or empty.
    pub at: String,
}

/// Also those of the sessions before it. The newest first.
pub fn commits(conn: &Connection, session: &str) -> Result<Vec<Commit>> {
    let (mut all, mut known) = (Vec::new(), HashSet::new());
    for id in chain(conn, session)? {
        all.extend(own_commits(conn, &id)?.into_iter().filter(|commit| known.insert(commit.hash.clone())));
    }
    Ok(all)
}

const MOST: usize = 500;

/// Whether a session of the chat has more than `commits` gives.
// shortcut: a device gets about the newest 2,500 links of a session on another one, and nobody says when that cut some.
pub fn more_commits(conn: &Connection, session: &str) -> Result<bool> {
    let mut count = conn.prepare_cached("SELECT count(*) FROM edge WHERE src = ?1 AND rel = 'committed'")?;
    for id in chain(conn, session)? {
        if count.query_row([id], |r| r.get::<_, i64>(0))? > MOST as i64 {
            return Ok(true);
        }
    }
    Ok(false)
}

// shortcut: shows the newest 500 commits, add paging when somebody misses the others.
fn own_commits(conn: &Connection, session: &str) -> Result<Vec<Commit>> {
    conn.prepare_cached(&format!(
        "SELECT n.label, coalesce(strftime('%Y-%m-%d %H:%M', e.at, 'localtime'), '') FROM edge e JOIN node n ON n.id = e.dst
         WHERE e.src = ?1 AND e.rel = 'committed' ORDER BY e.at DESC, n.label LIMIT {MOST}"
    ))?
    .query_map([session], |r| Ok(commit(&r.get::<_, String>(0)?, r.get(1)?)))?
    .collect()
}

pub(super) fn commit(label: &str, at: String) -> Commit {
    let (hash, message) = label.split_once(' ').unwrap_or((label, ""));
    Commit { hash: hash.into(), message: message.into(), at }
}

/// Also those of the sessions before it. The newest first.
pub fn files(conn: &Connection, session: &str) -> Result<Vec<String>> {
    let (mut all, mut known) = (Vec::new(), HashSet::new());
    for id in chain(conn, session)? {
        all.extend(own_files(conn, &id)?.into_iter().filter(|file| known.insert(file.clone())));
    }
    Ok(all)
}

// shortcut: shows the newest 500 files, add paging if a session ever has more.
fn own_files(conn: &Connection, session: &str) -> Result<Vec<String>> {
    conn.prepare_cached(
        "SELECT n.label FROM edge e JOIN node n ON n.id = e.dst
         WHERE e.src = ?1 AND e.rel = 'edited' ORDER BY n.at DESC, n.label LIMIT 500",
    )?
    .query_map([session], |r| r.get(0))?
    .collect()
}

pub fn changed(conn: &Connection, message: i64) -> Result<Vec<Step>> {
    conn.prepare_cached(
        "WITH here AS (SELECT e.dst AS owner, e.at AS at FROM edge e JOIN node n ON n.id = e.src WHERE n.rowid = ?1 AND e.rel = 'said_in'),
           before AS (SELECT coalesce(max(e.at), '') AS at FROM edge e, here WHERE e.dst = here.owner AND e.rel = 'said_in' AND e.at < here.at)
         SELECT e.rel, n.label FROM here, before, edge e JOIN node n ON n.id = e.dst
         WHERE e.src = here.owner AND e.rel IN ('edited', 'committed') AND e.at > before.at AND e.at <= here.at ORDER BY e.at, n.label",
    )?
    .query_map([message], |r| {
        let (rel, label): (String, String) = (r.get(0)?, r.get(1)?);
        Ok(if rel == "edited" {
            Step::new(Kind::Changed, &label)
        } else {
            let Commit { hash, message, .. } = commit(&label, String::new());
            Step { more: hash, ..Step::new(Kind::Committed, &message) }
        })
    })?
    .collect()
}
