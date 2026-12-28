//! What the graph notes of thoughts, steps and turns, and how a session gets the notes that an older AgentMind did not make.

use super::{LONGEST, Res, file, titled, transcript};
use crate::ingest::{Agent, Ingester};
use crate::opencode;
use crate::pictures;
use crate::secrets::clean;
use crate::store::{Store, clip, put_edge, put_node};
use rusqlite::{
    Connection, OptionalExtension, Result, Transaction, TransactionBehavior, params, params_from_iter,
    types::Value as SqlValue,
};
use std::path::Path;

/// Notes that `owner`, a session or a sub-agent, thought. What it thought stays in the transcript, except for the title.
pub(crate) fn put_thought(
    tx: &Transaction,
    owner: &str,
    key: &str,
    at: &str,
    (text, ms): (&str, Option<i64>),
) -> Result<()> {
    let ms = ms.filter(|ms| (0..LONGEST).contains(ms));
    if text.is_empty() && ms.is_none() {
        return Ok(());
    }
    let (title, more) = titled(text);
    tx.prepare_cached(
        "INSERT INTO thought(owner, key, at, title, ms, text) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT(owner, key) DO UPDATE SET at = max(at, excluded.at), title = iif(excluded.title = '', title, excluded.title),
           ms = coalesce(excluded.ms, ms), text = max(text, excluded.text)",
    )?
    .execute(params![owner, key, at, clip(&clean(title), 80), ms, !more.trim().is_empty()])?;
    Ok(())
}

/// Notes the end of a turn. Without `ms` this is only the last answer so far: it counts from the question, and a later end
/// after the same question takes its place.
pub(crate) fn end_turn(tx: &Transaction, owner: &str, at: &str, ms: Option<i64>) -> Result<()> {
    if at.is_empty() {
        return Ok(());
    }
    let exact = ms.is_some();
    let said = "FROM edge e JOIN node n ON n.id = e.src WHERE e.dst = ?1 AND e.rel = 'said_in' AND n.label = 'user'";
    let ms = match ms {
        Some(ms) => {
            // The answers of this turn, which were its end until now.
            tx.prepare_cached("DELETE FROM turn_time WHERE owner = ?1 AND ended <= ?2 AND ended >= strftime('%Y-%m-%dT%H:%M:%fZ', ?2, (-?3 / 1000.0) || ' seconds')")?
                .execute(params![owner, at, ms])?;
            Some(ms)
        }
        None => {
            tx.prepare_cached(&format!(
                "DELETE FROM turn_time WHERE owner = ?1 AND NOT exact AND ended < ?2
                   AND ended >= coalesce((SELECT e.at {said} AND e.at <= ?2 ORDER BY e.at DESC LIMIT 1), '')"
            ))?
            .execute([owner, at])?;
            let before: Option<String> = tx
                .prepare_cached("SELECT max(ended) FROM turn_time WHERE owner = ?1 AND ended < ?2")?
                .query_row([owner, at], |r| r.get(0))?;
            let asked: Vec<i64> = tx
                .prepare_cached(&format!(
                    "SELECT CAST(round((julianday(?2) - julianday(e.at)) * 86400000) AS INTEGER) {said}
                     AND e.at > ?3 AND e.at <= ?2 AND julianday(?2) IS NOT NULL AND julianday(e.at) IS NOT NULL ORDER BY e.at LIMIT 2"
                ))?
                .query_map([owner, at, before.as_deref().unwrap_or_default()], |r| r.get(0))?
                .collect::<Result<_>>()?;
            // Before the first known end there can be turns that were read when the graph knew no ends.
            asked.first().copied().filter(|_| before.is_some() || asked.len() == 1)
        }
    };
    let ms = ms.filter(|ms| (0..LONGEST).contains(ms));
    tx.prepare_cached("INSERT OR REPLACE INTO turn_time(owner, ended, ms, exact) VALUES (?1, ?2, ?3, ?4)")?
        .execute(params![owner, at, ms, exact])?;
    Ok(())
}

/// Notes that `owner` used a tool, so that the closed line can be there. What it did stays in the transcript.
pub(crate) fn put_worked(tx: &Transaction, owner: &str, at: &str) -> Result<()> {
    tx.prepare_cached("INSERT OR IGNORE INTO worked(owner, at) VALUES (?1, ?2)")?.execute([owner, at]).map(drop)
}

/// Notes that a session goes on with another model than `before`, when it had one.
pub(crate) fn put_model(
    tx: &Transaction,
    owner: &str,
    at: &str,
    before: Option<&str>,
    now: Option<&str>,
) -> Result<()> {
    if let (Some(before), Some(now)) = (before, now)
        && before != now
    {
        let sql = "INSERT OR REPLACE INTO model_change(owner, at, model) VALUES (?1, ?2, ?3)";
        tx.prepare_cached(sql)?.execute([owner, at, now])?;
    }
    Ok(())
}

/// Before a transcript that was rewritten is read again.
pub(crate) fn forget(tx: &Transaction, owner: &str) -> Result<()> {
    for table in ["thought", "turn_time", "worked", "model_change"] {
        tx.execute(&format!("DELETE FROM {table} WHERE owner = ?1"), [owner])?;
    }
    Ok(())
}

/// A transcript that was read before the graph noted thoughts, steps, turns and the pictures of a person.
pub struct Unnoted {
    path: String,
    owner: String,
}

/// What is missing of a session or a sub-agent. None when nothing is, or when its transcript is not on this computer.
pub fn unnoted(conn: &Connection, owner: &str) -> Result<Option<Unnoted>> {
    let Some(path) = transcript(conn, owner)?.0 else { return Ok(None) };
    let old: bool =
        conn.prepare_cached("SELECT NOT noted FROM source WHERE path = ?1")?.query_row([&path], |r| r.get(0))?;
    Ok(old.then(|| Unnoted { path, owner: owner.into() }))
}

/// The notes of one transcript, in a graph of their own in memory.
pub struct Notes(Unnoted, Store);

impl Unnoted {
    /// Reads the whole transcript with the usual reader, which can take a while. The real graph is not touched, so nothing
    /// can be in it twice. None when the transcript is gone.
    pub fn read(self) -> Res<Option<Notes>> {
        let mut store = Store::open(Path::new(":memory:"))?;
        let mut ingester = Ingester::new();
        ingester.only_notes = true;
        let agent = Agent::of_source(&self.path);
        let found = if agent == Agent::OpenCode {
            let Some((db, id)) = self.path.rsplit_once('#') else { return Ok(None) };
            let Some(db) = opencode::Database::open(Path::new(db))? else { return Ok(None) };
            match db.sessions.iter().find(|session| session.id == id) {
                Some(session) => db.read(&mut ingester, &mut store, session)?,
                None => false,
            }
        } else {
            match file(&self.path) {
                Some(file) => ingester.file(&mut store, agent, &file)?,
                None => false,
            }
        };
        Ok(found.then_some(Notes(self, store)))
    }
}

impl Notes {
    /// Puts them into the graph. False when the transcript was read there in the meantime: then the next try does it.
    pub fn save(self, store: &mut Store) -> Result<bool> {
        let Notes(Unnoted { path, owner }, notes) = self;
        let read: i64 = notes.conn.query_row("SELECT offset FROM source", [], |r| r.get(0))?;
        let tx = store.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        if tx.execute(
            "UPDATE source SET noted = 1 WHERE path = ?1 AND NOT noted AND offset <= ?2",
            params![path, read],
        )? == 0
        {
            return Ok(false);
        }
        for (table, columns) in [
            ("thought", "owner, key, at, title, ms, text"),
            ("worked", "owner, at"),
            ("model_change", "owner, at, model"),
            ("turn_time", "owner, ended, ms, exact"),
        ] {
            let count = columns.split(", ").count();
            let marks = vec!["?"; count].join(", ");
            let mut put = tx.prepare(&format!("INSERT OR REPLACE INTO {table}({columns}) VALUES ({marks})"))?;
            let mut rows = notes.conn.prepare(&format!("SELECT {columns} FROM {table} WHERE owner = ?1"))?;
            let mut rows = rows.query([&owner])?;
            while let Some(row) = rows.next()? {
                let values = (0..count).map(|ix| row.get::<_, SqlValue>(ix)).collect::<Result<Vec<_>>>()?;
                put.execute(params_from_iter(values))?;
            }
        }
        let mut sent = notes.conn.prepare("SELECT id, kind, label, body, at FROM node WHERE kind IN ('message', 'submessage') AND label = 'user' AND body <> ''")?;
        let mut sent = sent.query([])?;
        while let Some(row) = sent.next()? {
            let [id, kind, who, body, at] =
                [row.get::<_, String>(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?];
            let count = pictures::split(&body).0;
            if count > 0 {
                let known: Option<String> =
                    tx.query_row("SELECT body FROM node WHERE id = ?1", [&id], |r| r.get(0)).optional()?;
                put_node(
                    &tx,
                    &id,
                    &kind,
                    &who,
                    &pictures::signed(count, pictures::split(known.as_deref().unwrap_or(&body)).1),
                    &at,
                )?;
                put_edge(&tx, &id, "said_in", &owner, &at)?;
            }
        }
        tx.commit()?;
        Ok(true)
    }
}
