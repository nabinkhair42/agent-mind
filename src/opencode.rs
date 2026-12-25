//! Reads OpenCode's sessions from its own database. Only the session tables are opened, read-only: the same file
//! holds login tokens in `account`, `credential` and `control_account`, which are never read.

use crate::ingest::{Agent, Ingester, Pass, Run, can_commit, iso, patched, said_in};
use crate::live::{self, uses};
use crate::models::Choice;
use crate::pictures;
use crate::secrets::clean;
use crate::steps::{end_turn, put_thought, put_worked, thought};
use crate::store::{Source, Store, clip, index_later, index_now, load_source, put_node, save_source};
use crate::subagents::Subagent;
use crate::turns::{Turn, Why};
use crate::usage::Meter;
use rusqlite::{Connection, OpenFlags, OptionalExtension, Row, Transaction, TransactionBehavior};
use serde_json::Value;
use std::collections::HashMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;
use std::time::Duration;

type Res<T> = Result<T, Box<dyn std::error::Error>>;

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

/// OpenCode's names for the errors that say that no credit is left.
const NO_CREDIT: [&str; 7] = [
    "provider.quota", "provider.go-limit", "provider.free-limit", "provider.budget-limit", "provider.model-budget-limit", "provider.chatgpt-limit",
    "provider.chatgpt-workspace-limit",
];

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
        if !db.exists() {
            return Ok(None);
        }
        let theirs = Connection::open_with_flags(db, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX)?;
        theirs.busy_timeout(Duration::from_secs(5))?;
        let tables = if theirs.table_exists(None, "session_v2")? { V2 } else { V1 };
        let row = |r: &Row| -> rusqlite::Result<Session> {
            Ok(Session { id: r.get(0)?, parent: r.get(1)?, directory: r.get(2)?, title: r.get(3)?, updated: r.get(4)? })
        };
        let sessions: Vec<Session> = theirs
            .prepare(tables.sessions)?
            .query_map([], |r| Ok(row(r).ok()))? // One odd row does not hide the others.
            .filter_map(Result::transpose)
            .collect::<Result<_, _>>()?;
        let parents: HashMap<String, String> = sessions.iter().filter_map(|s| Some((s.id.clone(), s.parent.clone()?))).collect();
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
        let Self { theirs, tables, parents, .. } = self;
        let key = |id: &str| format!("{}#{id}", self.path);
        // The session at the top leads them all. The limit is for a circle, which nothing rules out.
        let above = std::iter::successors(session.parent.as_ref(), |id| parents.get(*id)).take(64);
        let top = above.last();
        let mut agent = top.map(|top| Subagent::new(top, &session.id, session.parent.as_deref().filter(|p| p != top)));
        // A session without `used` is from a graph that knew no models, and one that is not counted from before tokens.
        let known: Option<i64> = store
            .conn
            .prepare_cached("SELECT iif(used IS NULL AND ?2 OR counted = 0, -1, modified) FROM source WHERE path = ?1")?
            .query_row((key(&session.id), top.is_none()), |r| r.get(0))
            .optional()?;
        // A graph from before sub-agents reads them again.
        let unknown = match &mut agent {
            Some(agent) => !agent.load(&store.conn)?,
            None => false,
        };
        if known == Some(session.updated) && !unknown {
            return Ok(false);
        }
        let tx = store.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        index_later(&tx)?;
        let mut src = if unknown { Source::default() } else { load_source(&tx, &key(&session.id))? };
        (src.session, src.cwd) = (session.id.clone(), session.directory.clone());
        if !session.title.is_empty() {
            src.title = clip(&clean(&session.title), 80);
        }
        let mut pass = Pass::new(src, top.map(String::as_str));
        pass.agent = agent;
        let before = if pass.subagent { Turn::default() } else { Turn::load(&tx, &session.id)? };
        pass.last = before.clone();
        // A message that was still being written last time has a newer `time_updated` now and is read again.
        let mut rows = theirs.prepare_cached(tables.messages)?;
        let from = pass.src.offset as i64;
        let (mut used, all) = (pass.src.used.clone().unwrap_or_default(), (pass.src.used.is_none() && !pass.subagent) || !pass.src.counted);
        let mut meter = Meter::new(&tx, Agent::OpenCode, Path::new(&self.path), pass.session.trim_start_matches("session:"), pass.subagent)?;
        let mut rows = rows.query((&session.id, if all { 0 } else { from }))?;
        let (mut last_at, first, mut turn) = (String::new(), pass.src.modified == 0, live::Turn::default());
        while let Some(row) = rows.next()? {
            let columns = || -> rusqlite::Result<(String, String, i64, String, i64)> { Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(5)?)) };
            let Ok((id, kind, created, data, updated)) = columns() else { continue };
            let data: Value = serde_json::from_str(&data).unwrap_or_default();
            if kind == "assistant" {
                // Version 1 has the names beside each other. What it calls a variant is the effort.
                let model = data["model"]["id"].as_str().or(data["modelID"].as_str());
                let now = Choice::new(model, data["model"]["variant"].as_str().or(data["variant"].as_str()));
                used = if now.model.is_some() { now } else { used };
            }
            meter.opencode(&kind, &data, created);
            if updated <= from {
                continue; // Read before, and only looked at for its model and its tokens.
            }
            let at = iso(&tx, &Value::from(created))?;
            // Version 1 has no row for the end of a turn: its last answer tells how it finished, or failed.
            let finish = data["finish"].as_str().is_some_and(|f| f != "tool-calls" && f != "unknown") || data["error"].is_object();
            let last = kind == "assistant" && data["role"] == "assistant" && finish;
            if let Some(agent) = &mut pass.agent {
                agent.seen(&at);
                match kind.as_str() {
                    "assistant" if last => agent.running = None,
                    "user" | "assistant" => agent.running = Some(0),
                    "idle" => agent.running = None, // Written when a turn ends, however it ends.
                    _ => {}
                }
                if let Some(role) = data["agent"].as_str() {
                    agent.role = role.into();
                }
            }
            match kind.as_str() {
                "user" => {
                    let mut text = data["text"].as_str().unwrap_or_default().to_string();
                    let mut files = data["files"].clone();
                    if text.is_empty() && files.is_null() {
                        // Version 1. OpenCode adds parts of its own, which it marks.
                        let parts = parts(theirs, tables, &id)?;
                        let typed = parts.iter().filter(|p| p["type"] == "text" && p["synthetic"] != true && p["ignored"] != true);
                        text = typed.filter_map(|p| p["text"].as_str()).collect::<Vec<_>>().join("\n\n");
                        files = Value::from(parts);
                    }
                    text = pictures::signed(pictures::count(Agent::OpenCode, &files), &text);
                    if !text.trim().is_empty() {
                        said_in(&tx, &mut pass, "user", text.trim(), &at, &id)?;
                    }
                }
                "assistant" => {
                    turn = live::Turn::default(); // The tools of the answer before this one are over.
                    let parts = all_parts(theirs, tables, &id, &data)?;
                    // Until then what has no end is still running.
                    let (completed, over) = (&data["time"]["completed"], data["time"]["completed"].is_number() || data["error"].is_object());
                    let mut text = Vec::new();
                    for (ix, part) in parts.iter().enumerate() {
                        match part["type"].as_str() {
                            Some("text") => text.extend(part["text"].as_str().map(str::trim).filter(|t| !t.is_empty())),
                            Some("tool") => {
                                let runs = part["state"]["status"] == "running";
                                if let Some(tools) = pass.agent.as_mut().and_then(|agent| agent.running.as_mut()).filter(|_| runs) {
                                    *tools += 1;
                                    let name = part["name"].as_str().or(part["tool"].as_str()).unwrap_or_default();
                                    turn.take(uses(&format!("{id}.{ix}"), name, &part["state"]["input"]), updated / 1000);
                                }
                                if let Some(owner) = pass.owner() {
                                    put_worked(&tx, &owner, &at)?;
                                }
                                if !ingester.only_notes {
                                    tool(ingester, &tx, &mut pass, part, &at)?
                                }
                            }
                            Some("reasoning") => {
                                if let (Some((text, ms)), Some(owner)) = (thought(Agent::OpenCode, part), pass.owner())
                                    && (ms.is_some() || over)
                                {
                                    // With the time of its message, or it would count for the next one.
                                    put_thought(&tx, &owner, &format!("{id}.{ix}"), &at, (text.as_str(), ms))?;
                                }
                            }
                            _ => {}
                        }
                    }
                    if !text.is_empty() {
                        said_in(&tx, &mut pass, "assistant", &text.join("\n\n"), &at, &id)?;
                    }
                    last_at = last_at.max(iso(&tx, completed)?); // Its words are whole now, and the time of the message stays.
                    if let Some(owner) = pass.owner().filter(|_| last && completed.is_number()) {
                        end_turn(&tx, &owner, &iso(&tx, completed)?, None)?;
                    }
                }
                // Version 2 writes one when a turn ends, but not when OpenCode itself is closed.
                "idle" => {
                    if let Some(owner) = pass.owner() {
                        end_turn(&tx, &owner, &at, None)?;
                    }
                    match data["outcome"].as_str() {
                        Some("succeeded") => pass.last.answers(&at),
                        Some("interrupted") => pass.last.stops(&at, Why::Stopped, None),
                        _ => {
                            let error = &data["error"];
                            let credit = error["type"].as_str().is_some_and(|kind| NO_CREDIT.contains(&kind));
                            let until = error["retryAfterMs"].as_i64().filter(|_| credit).map(|ms| (created.saturating_add(ms)) / 1000);
                            pass.last.stops(&at, if credit { Why::Credit } else { Why::Error }, until)
                        }
                    }
                }
                _ => {}
            }
            pass.src.offset = pass.src.offset.max(updated as u64);
            last_at = last_at.max(at);
        }
        drop(rows);
        if !pass.subagent && !ingester.only_notes && (!last_at.is_empty() || first) {
            let at = if last_at.is_empty() { iso(&tx, &Value::from(session.updated))? } else { last_at.clone() };
            let project = ingester.project(&tx, &pass.src.cwd)?;
            let title = if pass.src.title.is_empty() { "Untitled session" } else { &pass.src.title };
            let project_id = format!("project:{}", project.id);
            put_node(&tx, &project_id, "project", &project.label, "", &at)?;
            put_node(&tx, &pass.session, "session", title, &used.body(), &at)?;
            let session_node = pass.session.clone();
            pass.link(&tx, &session_node, "in", &project_id, &at)?;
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
        save_source(&tx, &key(&session.id), &pass.src)?;
        index_now(&tx)?;
        tx.commit()?;
        Ok(changed)
    }
}

/// The parts of the assistant's messages after `from`, up to and with `to`, in order. None when `to` is gone.
pub(crate) fn between(db: &Path, session: &str, from: &str, to: &str) -> Res<Option<Vec<Value>>> {
    let Some(Database { theirs, tables, .. }) = Database::open(db)? else { return Ok(None) };
    let mut rows = theirs.prepare(tables.messages)?;
    let mut rows = rows.query((session, 0))?;
    let mut found = Vec::new();
    while let Some(row) = rows.next()? {
        let (Ok(id), Ok(kind), Ok(data)) = (row.get::<_, String>(0), row.get::<_, String>(1), row.get::<_, String>(3)) else { continue };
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

/// The files that a person sent with one message, and the message as its rows have it.
pub(crate) fn files(db: &Path, message: &str) -> Res<(Value, String)> {
    let Some(Database { theirs, tables, .. }) = Database::open(db)? else { return Ok(Default::default()) };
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
        let start = [&part["time"]["created"], &part["time"]["start"], &part["state"]["time"]["start"]].into_iter().find_map(Value::as_f64);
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

/// A tool call that edited a file, applied a patch or ran a command.
fn tool(ingester: &mut Ingester, tx: &Transaction, pass: &mut Pass, part: &Value, at: &str) -> Res<()> {
    let (input, state) = (&part["state"]["input"], &part["state"]);
    match part["name"].as_str().or(part["tool"].as_str()) {
        Some("edit" | "write") => {
            if let Some(path) = input["path"].as_str().or(input["filePath"].as_str()) {
                ingester.edited(tx, pass, path, at)?;
            }
        }
        Some("patch" | "apply_patch") => {
            for file in patched(input["patchText"].as_str().unwrap_or_default()).collect::<Vec<_>>() {
                ingester.edited(tx, pass, &file, at)?;
            }
        }
        Some("shell" | "bash") if state["status"] == "completed" => {
            let Some(command) = input["command"].as_str().filter(|c| can_commit(c)) else { return Ok(()) };
            let cwd = input["workdir"].as_str().unwrap_or(&pass.src.cwd).to_string();
            let output: Vec<&str> = state["content"].as_array().into_iter().flatten().filter_map(|c| c["text"].as_str()).collect();
            let output = state["output"].as_str().map_or_else(|| output.join("\n"), str::to_string);
            let from = part["time"]["created"].as_f64().or(state["time"]["start"].as_f64()).map_or(0, |ms| (ms / 1000.) as i64);
            // The message can be much older than what the command did.
            let end = [&part["time"]["completed"], &state["time"]["end"]].into_iter().find(|end| end.is_number());
            let end = end.map(|end| iso(tx, end)).transpose()?.filter(|end| !end.is_empty());
            ingester.commits_of(tx, pass, Run { command, cwd: &cwd, from, output: &output }, end.as_deref().unwrap_or(at))?;
        }
        _ => {}
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn made_up(dir: &Path) -> std::path::PathBuf {
        let db = dir.join("opencode.db");
        let conn = Connection::open(&db).unwrap();
        conn.execute_batch(
            "CREATE TABLE session_v2(id TEXT PRIMARY KEY, project_id TEXT, parent_id TEXT, directory TEXT, title TEXT, time_created INTEGER, time_updated INTEGER);
             CREATE TABLE session_message(id TEXT PRIMARY KEY, session_id TEXT, type TEXT, seq INTEGER, time_created INTEGER, time_updated INTEGER, data TEXT);
             CREATE TABLE session_part(message_id TEXT, session_id TEXT, ordinal INTEGER, type TEXT, call_id TEXT, time_created INTEGER, time_updated INTEGER, data TEXT);
             CREATE TABLE credential(id TEXT, token TEXT);
             INSERT INTO credential VALUES ('x', 'quokka-token-77');",
        )
        .unwrap();
        conn.close().unwrap();
        db
    }

    fn column(store: &Store, sql: &str) -> Vec<String> {
        store.conn.prepare(sql).unwrap().query_map([], |r| r.get(0)).unwrap().map(|r| r.unwrap()).collect()
    }

    #[test]
    fn what_cannot_be_read_hides_nothing_else() {
        let dir = std::env::temp_dir().join(format!("agentmind-opencode-odd-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("shop")).unwrap();
        let db = made_up(&dir);
        let theirs = Connection::open(&db).unwrap();
        let folder = dir.join("shop").to_string_lossy().into_owned();
        let far = i64::MAX / 2;
        for (n, id) in ["ses_1", "ses_2", "ses_3"].into_iter().enumerate() {
            theirs.execute("INSERT INTO session_v2 VALUES (?1, 'p', NULL, ?2, ?1, ?3, 1798091000000)", (id, &folder, n as i64)).unwrap();
        }
        theirs
            .execute_batch(&format!(
                r#"INSERT INTO session_v2 VALUES ('ses_odd', 'p', NULL, NULL, NULL, 0, 'soon');
                   INSERT INTO session_message VALUES
                     ('a', 'ses_1', 'user', 1, 1798091000000, 1798091000000, '{{"text":"in the first"}}'),
                     ('b', 'ses_2', 'user', 1, {far}, {far}, '{{"text":"at no time"}}'),
                     ('c', 'ses_2', 'user', 2, 1798091000000, 1798091000000, x'00'),
                     ('d', 'ses_2', 'assistant', 3, 1798091000000, 1798091000000, '{{}}'),
                     ('e', 'ses_3', 'user', 1, 1798091000000, 1798091000000, '{{"text":"in the third"}}');
                   INSERT INTO session_part VALUES
                     ('d', 'ses_2', 0, 'text', NULL, 1, 1, '[1]'), ('d', 'ses_2', 1, 'text', NULL, 1, 1, 'no JSON'),
                     ('d', 'ses_2', 2, 'text', NULL, 1, 1, '{{"text":"in the second"}}');"#
            ))
            .unwrap();
        let mut store = Store::open(&dir.join("graph.db")).unwrap();
        // The first session cannot be stored. That is its own problem, and leaves nothing half done behind.
        store.conn.execute_batch("CREATE TRIGGER no BEFORE INSERT ON node WHEN new.label = 'ses_1' BEGIN SELECT RAISE(ABORT, 'made up'); END").unwrap();
        let mut ingester = Ingester::new();
        let said = "SELECT body FROM node WHERE kind = 'message' ORDER BY body";
        assert!(read(&mut ingester, &mut store, &db).unwrap());
        assert_eq!(column(&store, said), ["in the second", "in the third"]);
        store.conn.execute_batch("DROP TRIGGER no").unwrap();
        assert!(read(&mut ingester, &mut store, &db).unwrap());
        assert_eq!(column(&store, said), ["in the first", "in the second", "in the third"]);
        assert!(!read(&mut ingester, &mut store, &db).unwrap());
        assert_eq!(column(&store, "SELECT id FROM node WHERE kind = 'project'").len(), 1, "one folder is one project");
        drop((store, theirs));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn thoughts_steps_and_turns_are_known_while_a_message_grows() {
        use crate::steps::{Kind, stretch};
        let dir = std::env::temp_dir().join(format!("agentmind-opencode-steps-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let db = made_up(&dir);
        let theirs = Connection::open(&db).unwrap();
        let start = 1_798_091_000_000i64;
        let put = |id: &str, kind: &str, seq: i64, at: i64, data: Value| {
            theirs.execute("INSERT OR REPLACE INTO session_message VALUES (?1, 'ses_1', ?2, ?3, ?4, ?5, ?6)", (id, kind, seq, start + at, start + at + seq, data.to_string())).unwrap();
            theirs.execute("INSERT OR REPLACE INTO session_v2 VALUES ('ses_1', 'p', NULL, '/none/shop', 'Cents', ?1, ?2)", (start, start + at + seq)).unwrap();
        };
        let thinking = |ended: Option<i64>| json!({"type":"reasoning","text":"**Counting**\n\nIn cents.","time":{"created":start + 1000,"completed":ended.map(|ms| start + ms)}});
        let failed = json!({"type":"tool","name":"bash","state":{"status":"error","input":{"command":"cargo test"},"error":{"message":"left: 1049"}},"time":{"created":start + 4000,"ran":start + 4000,"completed":start + 9000}});
        let mut store = Store::open(&dir.join("graph.db")).unwrap();
        let mut ingester = Ingester::new();
        put("m1", "user", 1, 0, json!({"text":"Count in cents"}));
        put("m2", "assistant", 2, 1000, json!({"content":[thinking(None)]}));
        read(&mut ingester, &mut store, &db).unwrap();
        assert_eq!(column(&store, "SELECT title FROM thought"), [""; 0], "it still thinks");

        put("m2", "assistant", 3, 1000, json!({"content":[thinking(Some(3000)), failed, {"type":"text","text":"One test"}]}));
        read(&mut ingester, &mut store, &db).unwrap();
        put("m2", "assistant", 4, 1000, json!({"content":[thinking(Some(3000)), failed, {"type":"text","text":"One test fails."}]}));
        read(&mut ingester, &mut store, &db).unwrap();
        assert_eq!(column(&store, "SELECT title || ms || text FROM thought"), ["Counting20001"]);
        assert_eq!(column(&store, "SELECT owner FROM worked"), ["session:ses_1"]);
        let answer = store.conn.query_row("SELECT rowid FROM node WHERE body = 'One test fails.'", [], |r| r.get(0)).unwrap();
        let steps = stretch(&store.conn, answer).unwrap().unwrap().steps().unwrap().unwrap();
        let seen: Vec<_> = steps.iter().map(|step| (step.kind, step.text.as_str(), step.more.as_str(), step.ms, step.failed)).collect();
        assert_eq!(seen, [(Kind::Thought, "Counting", "In cents.", Some(2000), false), (Kind::Ran, "cargo test", "left: 1049", Some(5000), true)]);

        // A graph from before it noted these gets them when somebody opens the session.
        store.conn.execute_batch("DELETE FROM thought; DELETE FROM worked; UPDATE source SET noted = 0").unwrap();
        let old = crate::steps::unnoted(&store.conn, "session:ses_1").unwrap().unwrap();
        assert!(old.read().unwrap().unwrap().save(&mut store).unwrap());
        assert_eq!(column(&store, "SELECT title || ms || text FROM thought UNION ALL SELECT owner FROM worked"), ["Counting20001", "session:ses_1"]);
        assert_eq!(column(&store, "SELECT body FROM node WHERE kind = 'message' ORDER BY id"), ["Count in cents", "One test fails."]);
        drop((store, theirs));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn tokens_are_counted_once_also_in_a_graph_from_before() {
        let dir = std::env::temp_dir().join(format!("agentmind-opencode-tokens-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let db = made_up(&dir);
        let theirs = Connection::open(&db).unwrap();
        let start = 1_798_091_000_000i64;
        let tokens = json!({"input":5,"output":2,"reasoning":3,"cache":{"read":7,"write":1}});
        for (session, parent) in [("ses_1", None), ("ses_2", Some("ses_1"))] {
            theirs.execute("INSERT INTO session_v2 VALUES (?1, 'p', ?2, '/none/shop', 'Cents', ?3, ?3)", (session, parent, start)).unwrap();
            let ended = start + session.ends_with('2') as i64;
            let data = json!({"content":[{"type":"text","text":"Done"}],"tokens":tokens,"time":{"created":start,"completed":ended}});
            theirs.execute("INSERT INTO session_message VALUES (?1, ?1, 'assistant', 1, ?2, ?2, ?3)", (session, start, data.to_string())).unwrap();
        }
        let mut store = Store::open(&dir.join("graph.db")).unwrap();
        for old in ["", "DELETE FROM usage; UPDATE source SET counted = 0"] {
            store.conn.execute_batch(old).unwrap();
            assert!(read(&mut Ingester::new(), &mut store, &db).unwrap());
            assert_eq!(column(&store, "SELECT session || ' ' || sum(fresh) || ' ' || sum(output) FROM usage GROUP BY session"), ["session:ses_1 10 10"]);
            assert!(!read(&mut Ingester::new(), &mut store, &db).unwrap());
        }
        drop((store, theirs));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_failed_session_leaves_no_made_up_project_id_behind() {
        let dir = std::env::temp_dir().join(format!("agentmind-opencode-split-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("shop")).unwrap();
        let db = made_up(&dir);
        let theirs = Connection::open(&db).unwrap();
        let folder = dir.join("shop").to_string_lossy().into_owned();
        theirs.execute("INSERT INTO session_v2 VALUES ('ses_1', 'p', NULL, ?1, 'Coupons', 1, 1798091000000)", [&folder]).unwrap();
        let mut store = Store::open(&dir.join("graph.db")).unwrap();
        store.conn.execute_batch("CREATE TRIGGER no BEFORE INSERT ON source BEGIN SELECT RAISE(ABORT, 'made up'); END").unwrap();
        let mut ingester = Ingester::new();
        assert!(!read(&mut ingester, &mut store, &db).unwrap());
        store.conn.execute_batch("DROP TRIGGER no").unwrap();
        assert!(read(&mut ingester, &mut store, &db).unwrap());
        // AgentMind starts again and finds a second session in the same folder.
        theirs.execute("INSERT INTO session_v2 VALUES ('ses_2', 'p', NULL, ?1, 'Login', 2, 1798091000000)", [&folder]).unwrap();
        assert!(read(&mut Ingester::new(), &mut store, &db).unwrap());
        assert_eq!(column(&store, "SELECT id FROM node WHERE kind = 'project'").len(), 1);
        drop((store, theirs));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_commit_is_found_long_after_its_message_began() {
        let dir = std::env::temp_dir().join(format!("agentmind-opencode-commit-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let shop = dir.join("shop");
        std::fs::create_dir_all(&shop).unwrap();
        let git = |args: &[&str]| {
            let mut command = std::process::Command::new("git");
            let command = command.current_dir(&shop).env("GIT_CONFIG_GLOBAL", dir.join("none")).env("GIT_CONFIG_NOSYSTEM", "1");
            let out = command.args(["-c", "user.name=x", "-c", "user.email=x@example.com"]).args(args).output().unwrap();
            assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
            String::from_utf8_lossy(&out.stdout).trim().to_string()
        };
        git(&["init", "-q"]);
        git(&["commit", "-q", "--allow-empty", "-m", "Add coupon support"]);
        let (hash, made) = (git(&["rev-parse", "HEAD"]), git(&["log", "-1", "--format=%ct"]).parse::<i64>().unwrap() * 1000);
        let db = made_up(&dir);
        let theirs = Connection::open(&db).unwrap();
        let state = json!({"status":"completed","input":{"command":"git commit -qm 'Add coupon support'"},"content":[]});
        let part = json!({"type":"tool","name":"bash","state":state,"time":{"created":made - 1000,"completed":made + 500}});
        let began = made - 8000;
        theirs.execute("INSERT INTO session_v2 VALUES ('ses_1', 'p', NULL, ?1, 'Coupons', ?2, ?2)", (shop.to_string_lossy(), began)).unwrap();
        let data = json!({"content":[part]}).to_string();
        theirs.execute("INSERT INTO session_message VALUES ('a', 'ses_1', 'assistant', 1, ?1, ?1, ?2)", (began, data)).unwrap();
        let mut store = Store::open(&dir.join("graph.db")).unwrap();
        read(&mut Ingester::new(), &mut store, &db).unwrap();
        let found = column(&store, "SELECT id FROM node WHERE kind = 'commit'");
        assert!(found.len() == 1 && found[0].ends_with(&hash), "{found:?}");
        drop((store, theirs));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_helper_of_a_helper_works_for_the_session_a_person_started() {
        let dir = std::env::temp_dir().join(format!("agentmind-opencode-helpers-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let db = made_up(&dir);
        let theirs = Connection::open(&db).unwrap();
        // The last two started each other, which must not be followed forever.
        for (id, parent) in [("top", None), ("child", Some("top")), ("grandchild", Some("child")), ("a", Some("b")), ("b", Some("a"))] {
            theirs.execute("INSERT INTO session_v2 VALUES (?1, 'p', ?2, '/w', ?1, 0, 1798091000000)", (id, parent)).unwrap();
        }
        let edit = json!({"content":[{"type":"tool","name":"edit","state":{"input":{"path":"/w/deep.rs"}}}]}).to_string();
        theirs.execute("INSERT INTO session_message VALUES ('m', 'grandchild', 'assistant', 1, 1798091000000, 1798091000000, ?1)", [edit]).unwrap();
        let mut store = Store::open(&dir.join("graph.db")).unwrap();
        read(&mut Ingester::new(), &mut store, &db).unwrap();
        assert!(column(&store, "SELECT src FROM edge WHERE rel = 'edited'").contains(&"session:top".to_string()));
        drop((store, theirs));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn pictures_of_both_versions_are_found_again() {
        let dir = std::env::temp_dir().join(format!("agentmind-opencode-sent-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("1")).unwrap();
        let db = made_up(&dir);
        let theirs = Connection::open(&db).unwrap();
        theirs.execute_batch(
            r#"INSERT INTO session_v2 VALUES ('s', 'p', NULL, '/work/shop', 'Coupons', 1798091000000, 1798091000000);
               INSERT INTO session_message VALUES
                 ('a', 's', 'user', 1, 1798091000000, 1798091000000, '{"text":"","files":[{"data":"b25l","mime":"image/png","source":{"type":"inline"}},{"data":"eA==","mime":"text/plain"}]}'),
                 ('b', 's', 'user', 2, 1798091001000, 1798091001000, '{"text":"Why?","files":[{"uri":"media:00","mime":"image/png"}]}');"#,
        ).unwrap();
        let old = dir.join("1").join("opencode.db");
        let theirs_1 = Connection::open(&old).unwrap();
        theirs_1.execute_batch(
            r#"CREATE TABLE session(id TEXT, parent_id TEXT, directory TEXT, title TEXT, time_created INTEGER, time_updated INTEGER);
               CREATE TABLE message(id TEXT, session_id TEXT, time_created INTEGER, time_updated INTEGER, data TEXT);
               CREATE TABLE part(id TEXT, message_id TEXT, session_id TEXT, time_created INTEGER, time_updated INTEGER, data TEXT);
               INSERT INTO session VALUES ('t', NULL, '/work/shop', 'Coupons', 1798091000000, 1798091000000);
               INSERT INTO message VALUES ('c', 't', 1798091002000, 1798091002000, '{"role":"user"}');
               INSERT INTO part VALUES ('p1', 'c', 't', 1, 1, '{"type":"text","text":"And this?"}'),
                                       ('p2', 'c', 't', 1, 1, '{"type":"file","mime":"image/png","url":"data:image/png;base64,dHdv"}');"#,
        ).unwrap();
        let mut store = Store::open(&dir.join("graph.db")).unwrap();
        for db in [&db, &old] {
            read(&mut Ingester::new(), &mut store, db).unwrap();
        }
        let mut said = store.conn.prepare("SELECT rowid, body FROM node WHERE kind = 'message' ORDER BY at").unwrap();
        let said: Vec<(i64, String)> = said.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap().map(|r| r.unwrap()).collect();
        let found = said.into_iter().map(|(key, body)| {
            let read = pictures::place(&store.conn, key).unwrap().unwrap().read().unwrap();
            (body, read.into_iter().map(|one| if let pictures::Picture::Bytes(bytes) = one { bytes } else { Vec::new() }).collect::<Vec<_>>())
        });
        let expected = [("[Picture]", vec![b"one".to_vec()]), ("[Picture]\nWhy?", vec![Vec::new()]), ("[Picture]\nAnd this?", vec![b"two".to_vec()])];
        assert_eq!(found.collect::<Vec<_>>(), expected.map(|(body, bytes)| (body.to_string(), bytes)));
        drop((theirs, theirs_1));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn version_1_is_read_from_its_own_tables() {
        let dir = std::env::temp_dir().join(format!("agentmind-opencode1-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let db = dir.join("opencode.db");
        let theirs = Connection::open(&db).unwrap();
        let folder = dir.join("shop").to_string_lossy().into_owned();
        theirs
            .execute_batch(
                r#"CREATE TABLE session(id TEXT, parent_id TEXT, directory TEXT, title TEXT, time_created INTEGER, time_updated INTEGER);
                   CREATE TABLE message(id TEXT, session_id TEXT, time_created INTEGER, time_updated INTEGER, data TEXT);
                   CREATE TABLE part(id TEXT, message_id TEXT, session_id TEXT, time_created INTEGER, time_updated INTEGER, data TEXT);
                   INSERT INTO message VALUES ('m1', 'ses_1', 1798091000000, 1798091000000, '{"role":"user"}'),
                                              ('m2', 'ses_1', 1798091001000, 1798091001000, '{"role":"assistant","modelID":"gpt-6-sol","providerID":"openai","variant":"high"}'),
                                              ('m3', 'ses_2', 1798091001000, 1798091001000, '{"role":"assistant","agent":"explore","finish":"stop"}'),
                                              ('m4', 'ses_3', 1798091001000, 1798091001000, '{"role":"assistant","finish":"tool-calls"}');
                   INSERT INTO part VALUES
                     ('p1', 'm1', 'ses_1', 1, 1798091000000, '{"type":"text","text":"Add coupon support"}'),
                     ('p2', 'm1', 'ses_1', 1, 1798091000000, '{"type":"text","text":"text of a file","synthetic":true}'),
                     ('p3', 'm2', 'ses_1', 1, 1798091001000, '{"type":"text","text":"Coupons work now"}'),
                     ('p4', 'm2', 'ses_1', 1, 1798091002000, '{"type":"tool","callID":"c","tool":"bash","state":{"status":"completed","input":{"command":"git commit -m x"},"output":"[main 1a2b3c4] Add coupons","time":{"start":1798091001000,"end":1798091002000}}}');"#,
            )
            .unwrap();
        theirs.execute("INSERT INTO session VALUES ('ses_1', NULL, ?1, 'Coupons', 1798091000000, 1798091000000),
                                 ('ses_2', 'ses_1', ?1, 'Look', 1798091001000, 1798091001000), ('ses_3', 'ses_1', ?1, 'Test', 1798091001000, 1798091001000)", [&folder]).unwrap();
        let mut store = Store::open(&dir.join("graph.db")).unwrap();
        let mut ingester = Ingester::new();
        assert!(read(&mut ingester, &mut store, &db).unwrap());
        assert!(!read(&mut ingester, &mut store, &db).unwrap());
        assert_eq!(column(&store, "SELECT body FROM node WHERE kind = 'message' ORDER BY id"), ["Add coupon support", "Coupons work now"]);
        assert_eq!(column(&store, "SELECT label FROM node WHERE kind = 'commit'"), ["1a2b3c4 Add coupons"]);
        let used = "SELECT body FROM node WHERE kind = 'session'";
        assert_eq!(column(&store, used), ["gpt-6-sol\nhigh"]);
        // A graph from before it knew models looks for them once.
        store.conn.execute_batch("UPDATE node SET body = '' WHERE kind = 'session'; UPDATE source SET used = NULL").unwrap();
        assert!(read(&mut ingester, &mut store, &db).unwrap());
        assert_eq!(column(&store, used), ["gpt-6-sol\nhigh"]);
        assert!(!read(&mut ingester, &mut store, &db).unwrap());
        assert_eq!(column(&store, "SELECT body FROM node WHERE kind = 'subagent' ORDER BY id"), ["ended\nexplore", "0\n"]);
        // The end of an answer moves its session, or the board would keep the words that it had until then.
        theirs
            .execute_batch(
                r#"UPDATE part SET data = '{"type":"text","text":"Coupons work now. Ship it?"}', time_updated = 1798091007000 WHERE id = 'p3';
                   UPDATE message SET data = '{"role":"assistant","finish":"stop","time":{"completed":1798091007000}}', time_updated = 1798091007000 WHERE id = 'm2'"#,
            )
            .unwrap();
        assert!(read(&mut ingester, &mut store, &db).unwrap());
        let times = "SELECT strftime('%s', at) FROM node WHERE kind = 'session' OR body LIKE '%Ship it?' ORDER BY kind";
        assert_eq!(column(&store, times), ["1798091001", "1798091007"]);
        drop((store, theirs));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn sessions_and_subagents_are_read_from_the_database_as_they_grow() {
        let dir = std::env::temp_dir().join(format!("agentmind-opencode-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let db = made_up(&dir);
        let theirs = Connection::open(&db).unwrap();
        let mut store = Store::open(&dir.join("graph.db")).unwrap();
        let mut ingester = Ingester::new();
        let folder = dir.join("shop").to_string_lossy().into_owned();
        let session = |id: &str, parent: Option<&str>, title: &str, updated: i64| {
            theirs
                .execute("INSERT OR REPLACE INTO session_v2 VALUES (?1, 'p', ?2, ?3, ?4, 1798091000000, ?5)", (id, parent, &folder, title, updated))
                .unwrap();
        };
        let message = |id: &str, session: &str, kind: &str, seq: i64, at: i64, data: Value| {
            theirs
                .execute("INSERT OR REPLACE INTO session_message VALUES (?1, ?2, ?3, ?4, ?5, ?5, ?6)", (id, session, kind, seq, at, data.to_string()))
                .unwrap();
        };
        let edit = |path: &str| json!({"type":"tool","id":"c1","name":"edit","state":{"status":"completed","input":{"path":path}},"time":{"created":1798091100000_i64}});
        session("ses_one", None, "Add coupons", 1798091200000);
        message("msg_u1", "ses_one", "user", 1, 1798091000000, json!({"text":"Add coupon support"}));
        message("msg_a1", "ses_one", "assistant", 2, 1798091100000, json!({"model":{"id":"claude-opus-5-5","providerID":"anthropic"},"content":[{"type":"text","text":"Coupons now work"}, edit(&format!("{folder}/src/cart.rs"))]}));
        // A newer row keeps its parts in their own table, with the type as a column.
        message("msg_a2", "ses_one", "assistant", 3, 1798091150000, json!({"content":[]}));
        let patch = json!({"name":"patch","state":{"status":"completed","input":{"patchText":"*** Begin Patch\n*** Update File: src/login.rs\n+x"}},"time":{"created":1798091150000_i64}});
        theirs.execute("INSERT INTO session_part VALUES ('msg_a2', 'ses_one', 0, 'tool', 'c2', 0, 1798091150000, ?1)", [patch.to_string()]).unwrap();
        theirs.execute("INSERT INTO session_part VALUES ('msg_a2', 'ses_one', 1, 'text', NULL, 0, 1798091150000, ?1)", [json!({"text":"Login fixed"}).to_string()]).unwrap();
        session("ses_two", Some("ses_one"), "", 1798091300000);
        message("msg_s1", "ses_two", "assistant", 1, 1798091300000, json!({"content":[{"type":"text","text":"sub says"}, edit(&format!("{folder}/helper.rs"))], "agent": "explore"}));
        // One that the sub-agent started, and that still waits for a tool.
        session("ses_four", Some("ses_two"), "Read the helper", 1798091310000);
        message("msg_s4", "ses_four", "assistant", 1, 1798091310000, json!({"content":[{"type":"tool","name":"shell","state":{"status":"running","input":{"command":"ls"}}}]}));
        session("ses_three", None, "token=quokka77 in the title", 1798091400000);
        message("msg_u3", "ses_three", "user", 1, 1798091400000, json!({"text":"hello"}));

        assert!(read(&mut ingester, &mut store, &db).unwrap());
        assert!(!read(&mut ingester, &mut store, &db).unwrap(), "nothing changed");
        let mut said = column(&store, "SELECT body FROM node WHERE kind = 'message' ORDER BY id");
        said.sort();
        assert_eq!(said, ["Add coupon support", "Coupons now work", "Login fixed", "hello"]);
        let edited = "SELECT s.label || ' ' || n.label FROM edge e JOIN node n ON n.id = e.dst JOIN node s ON s.id = e.src WHERE rel = 'edited' AND s.kind = 'session' ORDER BY 1";
        assert_eq!(column(&store, edited), ["Add coupons helper.rs", "Add coupons src/cart.rs", "Add coupons src/login.rs"]);
        assert_eq!(column(&store, "SELECT label FROM node WHERE kind = 'session' ORDER BY label"), ["Add coupons", "token=[secret removed: token] in the title"]);
        assert_eq!(column(&store, "SELECT body FROM node WHERE kind = 'session' ORDER BY label"), ["claude-opus-5-5", ""]);
        assert!(store.search("quokka", "").unwrap().contains("Nothing found"));
        let agents = "SELECT id || '|' || label || '|' || replace(body, char(10), '|') || (SELECT group_concat('|' || rel || ' ' || dst, '') FROM edge WHERE src = n.id AND rel <> 'edited') FROM node n WHERE kind = 'subagent' ORDER BY rowid";
        let lead = "subagent:ses_one/ses_two|Untitled sub-agent|";
        let below = "subagent:ses_one/ses_four|Read the helper|1||part_of session:ses_one|started_by subagent:ses_one/ses_two";
        assert_eq!(column(&store, agents), [&format!("{lead}0|explore|part_of session:ses_one"), below]);
        assert_eq!(column(&store, "SELECT body FROM node WHERE kind = 'submessage'"), ["sub says"]);
        message("msg_s2", "ses_two", "idle", 2, 1798091450000, json!({"outcome":"succeeded"}));
        session("ses_two", Some("ses_one"), "", 1798091450000);
        // A graph from before sub-agents.
        store.conn.execute_batch("DELETE FROM edge WHERE src = 'subagent:ses_one/ses_four'; DELETE FROM node WHERE id = 'subagent:ses_one/ses_four'").unwrap();
        assert!(read(&mut ingester, &mut store, &db).unwrap() && !read(&mut ingester, &mut store, &db).unwrap());
        assert_eq!(column(&store, agents), [&format!("{lead}ended|explore|part_of session:ses_one"), below]);

        let ends = |seq: i64, at: i64, data: Value| {
            message(&format!("msg_i{seq}"), "ses_three", "idle", seq, at, data);
            session("ses_three", None, "Hello", at);
        };
        let mut waits = || {
            read(&mut ingester, &mut store, &db).unwrap();
            column(&store, "SELECT session || ' ' || why || ' ' || coalesce(until, '') FROM turn WHERE paused IS NOT NULL")
        };
        ends(2, 1798091500000, json!({"outcome":"interrupted"}));
        assert_eq!(waits(), ["ses_three stopped "]);
        ends(3, 1798091510000, json!({"outcome":"succeeded"}));
        assert!(waits().is_empty());
        ends(4, 1798091520000, json!({"outcome":"failed","error":{"type":"provider.go-limit","message":"made up","retryAfterMs":60000}}));
        assert_eq!(waits(), ["ses_three credit 1798091580"]);
        ends(5, 1798091530000, json!({"outcome":"failed","error":{"type":"provider.transport","message":"made up","retryAfterMs":60000}}));
        assert_eq!(waits(), ["ses_three error "]);

        message("msg_u2", "ses_one", "user", 4, 1798091500000, json!({"text":"And expiry dates"}));
        session("ses_one", None, "Add coupons", 1798091500000);
        assert!(read(&mut ingester, &mut store, &db).unwrap());
        assert_eq!(column(&store, "SELECT body FROM node WHERE kind = 'message'").len(), 5);
        assert_eq!(column(&store, "SELECT session FROM source ORDER BY session"), ["ses_four", "ses_one", "ses_three", "ses_two"]);

        session("ses_five", None, "", 1798091600000);
        message("msg_u5", "ses_five", "user", 1, 1798091600000, json!({"text":format!("Task from Ana{}Add a picture", crate::team::SIGNED)}));
        assert!(read(&mut ingester, &mut store, &db).unwrap());
        assert_eq!(column(&store, "SELECT label FROM node WHERE id = 'session:ses_five'"), ["Add a picture"]);
        drop((store, theirs));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
