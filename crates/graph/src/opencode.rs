//! Reads OpenCode's sessions from its own database. Only the session tables are opened, read-only: the same file
//! holds login tokens in `account`, `credential` and `control_account`, which are never read.

mod messages;

use crate::error::Res;
use crate::ingest::{Agent, Ingester, Pass, iso};
use crate::live;
use crate::secrets::clean;
use crate::steps::texts;
use crate::store::{Source, Store, clip, index_later, index_now, is_deleted, load_source, save_source};
use crate::subagents::Subagent;
use crate::turns::Turn;
use crate::usage::Meter;
use messages::Reading;
use rusqlite::{Connection, OpenFlags, OptionalExtension, Row, TransactionBehavior};
use serde_json::Value;
use std::collections::HashMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;
use std::time::Duration;

/// Where one version of OpenCode keeps things, as queries with the same columns. Version 2 copies what version 1
/// wrote into its own tables when it first starts, so only one of the two is ever read. A message from after the year
/// 9999 is left out: its time cannot be right, and nothing later would be read.
struct Tables {
    sessions: &'static str,
    messages: &'static str,
    message: &'static str,
    parts: &'static str,
}

const V2: Tables = Tables {
    sessions: "SELECT id, parent_id, coalesce(directory, ''), coalesce(title, ''), time_updated FROM session_v2
               ORDER BY parent_id IS NOT NULL, time_created",
    messages: "SELECT * FROM (
                 SELECT m.id, m.type, m.time_created, m.data, m.seq,
                   max(m.time_updated, coalesce((SELECT max(p.time_updated) FROM session_part p WHERE p.message_id = m.id), 0)) AS changed
                 FROM session_message m WHERE m.session_id = ?1)
               WHERE changed > ?2 AND max(time_created, changed) < 253402300800000 ORDER BY seq",
    message: "SELECT data FROM session_message WHERE id = ?1",
    parts: "SELECT type, data FROM session_part WHERE message_id = ?1 ORDER BY ordinal",
};

const V1: Tables = Tables {
    sessions: "SELECT id, parent_id, coalesce(directory, ''), coalesce(title, ''),
                 max(time_updated, coalesce((SELECT max(p.time_updated) FROM part p WHERE p.session_id = session.id), 0)) FROM session
               ORDER BY parent_id IS NOT NULL, time_created",
    messages: "SELECT * FROM (
                 SELECT m.id, iif(json_valid(m.data), json_extract(m.data, '$.role'), ''), m.time_created, m.data, m.time_created AS seq,
                   max(m.time_updated, coalesce((SELECT max(p.time_updated) FROM part p WHERE p.message_id = m.id), 0)) AS changed
                 FROM message m WHERE m.session_id = ?1)
               WHERE changed > ?2 AND max(time_created, changed) < 253402300800000 ORDER BY seq, id",
    message: "SELECT data FROM message WHERE id = ?1",
    parts: "SELECT iif(json_valid(data), json_extract(data, '$.type'), ''), data FROM part WHERE message_id = ?1 ORDER BY id",
};

/// One row of the session table.
pub struct Session {
    pub id: String,
    parent: Option<String>,
    directory: String,
    title: String,
    updated: i64,
}

/// Reads every session that changed since last time and returns whether any did. One that fails is left out.
pub fn read(ingester: &mut Ingester, store: &mut Store, db: &Path) -> Res<bool> {
    let mut changed = false;
    if let Some(db) = Database::open(db)? {
        for session in &db.sessions {
            match db.read(ingester, store, session) {
                Ok(new) => changed |= new,
                Err(e) => eprintln!("agentmind: skipped the OpenCode session {}: {e}", session.id),
            }
        }
    }
    Ok(changed)
}

/// OpenCode's database, open for reading.
pub struct Database {
    theirs: Connection,
    tables: Tables,
    path: String,
    /// Every session, helpers last.
    pub sessions: Vec<Session>,
    parents: HashMap<String, String>,
}

impl Database {
    /// None when this computer has no OpenCode.
    pub fn open(db: &Path) -> Res<Option<Self>> {
        let Some((theirs, tables)) = connect(db)? else { return Ok(None) };
        let row = |r: &Row| -> rusqlite::Result<Session> {
            Ok(Session { id: r.get(0)?, parent: r.get(1)?, directory: r.get(2)?, title: r.get(3)?, updated: r.get(4)? })
        };
        let sessions: Vec<Session> = theirs
            .prepare(tables.sessions)?
            .query_map([], |r| Ok(row(r).ok()))? // One odd row does not hide the others.
            .filter_map(Result::transpose)
            .collect::<Result<_, _>>()?;
        let parents: HashMap<String, String> =
            sessions.iter().filter_map(|s| Some((s.id.clone(), s.parent.clone()?))).collect();
        Ok(Some(Self { theirs, tables, path: db.to_string_lossy().into(), sessions, parents }))
    }

    /// Reads one session if it changed since last time, and returns whether it did. OpenCode bumps a session's
    /// `time_updated` for each message it adds, so that is all that is compared. A failure or a panic undoes only this one.
    pub fn read(&self, ingester: &mut Ingester, store: &mut Store, session: &Session) -> Res<bool> {
        let done = catch_unwind(AssertUnwindSafe(|| self.session(ingester, store, session)));
        let done = done.unwrap_or_else(|_| Err("an unexpected problem in AgentMind".into()));
        if done.is_err() {
            ingester.projects.clear(); // It can hold ids that were rolled back.
        }
        done
    }

    fn session(&self, ingester: &mut Ingester, store: &mut Store, session: &Session) -> Res<bool> {
        let key = format!("{}#{}", self.path, session.id);
        // The session at the top leads them all. The limit is for a circle, which nothing rules out.
        let above = std::iter::successors(session.parent.as_ref(), |id| self.parents.get(*id)).take(64);
        let top = above.last();
        let mut agent = top.map(|top| Subagent::new(top, &session.id, session.parent.as_deref().filter(|p| p != top)));
        // A session without `used` is from a graph that knew no models, and one that is not counted from before tokens.
        let known: Option<i64> = store
            .conn
            .prepare_cached("SELECT iif(used IS NULL AND ?2 OR counted = 0, -1, modified) FROM source WHERE path = ?1")?
            .query_row((&key, top.is_none()), |r| r.get(0))
            .optional()?;
        // A graph from before sub-agents reads them again.
        let unknown = match &mut agent {
            Some(agent) => !agent.load(&store.conn)?,
            None => false,
        };
        let lead = top.unwrap_or(&session.id);
        if known == Some(session.updated) && !unknown || is_deleted(&store.conn, lead)? {
            return Ok(false);
        }
        let tx = store.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        // Once more, because it can have happened since.
        if is_deleted(&tx, lead)? {
            return Ok(false);
        }
        index_later(&tx)?;
        let mut src = if unknown { Source::default() } else { load_source(&tx, &key)? };
        (src.session, src.cwd) = (session.id.clone(), session.directory.clone());
        if !session.title.is_empty() {
            src.title = clip(&clean(&session.title), 80);
        }
        let mut pass = Pass::new(src, top.map(String::as_str));
        pass.agent = agent;
        let before = if pass.subagent { Turn::default() } else { Turn::load(&tx, &session.id)? };
        pass.last = before.clone();
        let used = pass.src.used.clone().unwrap_or_default();
        let meter = Meter::new(&tx, Agent::OpenCode, Path::new(&self.path), pass.lead(), pass.subagent)?;
        let first = pass.src.modified == 0;
        let mut reading = Reading { pass, used, meter, last_at: String::new(), turn: live::Turn::default() };
        self.messages(ingester, &tx, &session.id, &mut reading)?;
        let Reading { mut pass, used, meter, last_at, turn } = reading;
        if !pass.subagent && !ingester.only_notes && (!last_at.is_empty() || first) {
            let at = if last_at.is_empty() { iso(&tx, &Value::from(session.updated))? } else { last_at.clone() };
            ingester.put_session(&tx, &mut pass, &used, &at)?;
        }
        let writes = tx.total_changes();
        if let Some(agent) = &pass.agent {
            agent.save(&tx, &pass.src.title)?;
            ingester.turns.insert(agent.id.clone(), turn);
        }
        if !pass.subagent {
            tx.execute("UPDATE node SET body = ?2 WHERE id = ?1 AND body <> ?2", [&pass.session, &used.body()])?;
        }
        pass.src.used = Some(used);
        if !pass.subagent && pass.last != before {
            pass.last.save(&tx, &session.id)?;
        }
        meter.save(&tx)?;
        let changed = first || !last_at.is_empty() || tx.total_changes() > writes;
        pass.src.modified = session.updated;
        pass.src.noted |= first;
        pass.src.counted = true;
        save_source(&tx, &key, &pass.src)?;
        index_now(&tx)?;
        tx.commit()?;
        Ok(changed)
    }
}

/// Without the list of sessions, which takes version 1 a fifth of a second. None when this computer has no OpenCode.
fn connect(db: &Path) -> Res<Option<(Connection, Tables)>> {
    if !db.exists() {
        return Ok(None);
    }
    let theirs = Connection::open_with_flags(db, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX)?;
    theirs.busy_timeout(Duration::from_secs(5))?;
    let tables = if theirs.table_exists(None, "session_v2")? { V2 } else { V1 };
    Ok(Some((theirs, tables)))
}

/// The parts of the assistant's messages after `from`, up to and with `to`, in order. None when `to` is gone.
pub(crate) fn between(db: &Path, session: &str, from: &str, to: &str) -> Res<Option<Vec<Value>>> {
    let Some((theirs, tables)) = connect(db)? else { return Ok(None) };
    let mut rows = theirs.prepare(tables.messages)?;
    let mut rows = rows.query((session, 0))?;
    let mut found = Vec::new();
    while let Some(row) = rows.next()? {
        let (Ok(id), Ok(kind), Ok(data)) = (row.get::<_, String>(0), row.get::<_, String>(1), row.get::<_, String>(3))
        else {
            continue;
        };
        if id == from {
            found.clear();
        } else if kind == "assistant" {
            found.extend(all_parts(&theirs, &tables, &id, &serde_json::from_str(&data).unwrap_or_default())?);
        }
        if id == to {
            return Ok(Some(found));
        }
    }
    Ok(None)
}

/// Every message of a session with its id, its kind, its data and its parts, in order.
pub(crate) fn each(db: &Path, session: &str, mut take: impl FnMut(&str, &str, &Value, &[Value])) -> Res<()> {
    let Some((theirs, tables)) = connect(db)? else { return Ok(()) };
    let mut rows = theirs.prepare(tables.messages)?;
    let mut rows = rows.query((session, 0))?;
    while let Some(row) = rows.next()? {
        let (Ok(id), Ok(kind), Ok(data)) = (row.get::<_, String>(0), row.get::<_, String>(1), row.get::<_, String>(3))
        else {
            continue;
        };
        let data = serde_json::from_str(&data).unwrap_or_default();
        take(&id, &kind, &data, &all_parts(&theirs, &tables, &id, &data)?);
    }
    Ok(())
}

/// The tool call with this id.
pub(crate) fn call(db: &Path, session: &str, id: &str) -> Res<Option<Value>> {
    let mut found = None;
    each(db, session, |_, _, _, parts| {
        found =
            found.take().or_else(|| parts.iter().find(|part| part["type"] == "tool" && call_id(part) == id).cloned())
    })?;
    Ok(found)
}

/// Version 1 has another name for it.
pub(crate) fn call_id(part: &Value) -> &Value {
    if part["callID"].is_string() { &part["callID"] } else { &part["id"] }
}

/// What a tool call gave back, or why it failed.
pub(crate) fn output(state: &Value) -> String {
    let output = [&state["error"]["message"], &state["error"], &state["output"]].into_iter().find_map(Value::as_str);
    output.map_or_else(|| texts(&state["content"]), String::from)
}

/// All that it gave back, with its pictures. Version 1 has those in a list of their own.
pub(crate) fn given(state: &Value) -> Value {
    [&state["content"], &state["attachments"]].into_iter().filter_map(Value::as_array).flatten().cloned().collect()
}

/// The message that comes after another one. None after the last one, and an error when that one is gone.
pub fn next(db: &Path, session: &str, message: &str) -> Res<Option<String>> {
    let Database { theirs, tables, .. } = Database::open(db)?.ok_or("OpenCode's database is gone.")?;
    let mut rows = theirs.prepare(tables.messages)?;
    let rows = rows
        .query_map((session, 0), |r| Ok((r.get(0).unwrap_or_default(), r.get(1).unwrap_or_default())))?
        .collect::<Result<Vec<_>, _>>()?;
    let mut rows = rows.into_iter().skip_while(|(id, _): &(String, String)| id != message);
    rows.next().ok_or("OpenCode does not know this message any more.")?;
    Ok(rows.find(|(_, kind)| kind == "user" || kind == "assistant").map(|(id, _)| id))
}

/// The files that a person sent with one message, and the message as its rows have it.
pub(crate) fn files(db: &Path, message: &str) -> Res<(Value, String)> {
    let Some((theirs, tables)) = connect(db)? else { return Ok(Default::default()) };
    let data: String = theirs.query_row(tables.message, [message], |r| r.get(0))?;
    let files = serde_json::from_str::<Value>(&data)?["files"].take();
    if !files.is_null() {
        return Ok((files, data));
    }
    let parts = Value::from(parts(&theirs, &tables, message)?);
    let rows = data + &parts.to_string();
    Ok((parts, rows))
}

/// Newer rows keep their parts in `session_part`, older ones inside `data.content`; a row can have both.
fn all_parts(theirs: &Connection, tables: &Tables, message: &str, data: &Value) -> rusqlite::Result<Vec<Value>> {
    let mut all = parts(theirs, tables, message)?;
    all.extend(data["content"].as_array().into_iter().flatten().filter(|part| part.is_object()).cloned());
    // The end of a thought can be written too late. What the agent said or did next shows when it was over.
    let mut next = None;
    for part in all.iter_mut().rev() {
        let start = [&part["time"]["created"], &part["time"]["start"], &part["state"]["time"]["start"]]
            .into_iter()
            .find_map(Value::as_f64);
        if part["type"] == "reasoning" {
            for end in ["completed", "end"] {
                if let (Some(late), Some(next), Some(start)) = (part["time"][end].as_f64(), next, start)
                    && (start..late).contains(&next)
                {
                    part["time"][end] = Value::from(next);
                }
            }
        } else {
            next = start.or(next);
        }
    }
    Ok(all)
}

/// The parts of one message, in order. In version 2 their `type` is a column, not part of the data. What is no
/// object is no part.
fn parts(theirs: &Connection, tables: &Tables, message: &str) -> rusqlite::Result<Vec<Value>> {
    theirs
        .prepare_cached(tables.parts)?
        .query_map([message], |r| {
            let (Ok(kind), Ok(data)) = (r.get::<_, String>(0), r.get::<_, String>(1)) else { return Ok(None) };
            let mut part = serde_json::from_str(&data).ok().filter(Value::is_object);
            if let Some(part) = &mut part {
                part["type"] = Value::from(kind);
            }
            Ok(part)
        })?
        .filter_map(Result::transpose)
        .collect()
}

#[cfg(test)]
mod tests;
