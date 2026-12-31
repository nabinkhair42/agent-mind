//! An agent begins a new session (ADR 0039). The first words of that session are the first message of an exchange, so both
//! can write in it, and the end of the work comes back as with `tell`.

use crate::approval::{What, approval};
use crate::exchange::{NUMBER, compose, frame_of_task, runs_here, writer};
use crate::runs::{Caller, is_known};
use crate::{Res, SCHEMA};
use agentmind::store::{Store, TELL};
use agentmind::team::{Mark, Peer, Way, sent_by, teller};
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

/// From one session in an hour, and how many of them may work at the same time. Each is a program that takes memory and
/// credit, and somebody has to answer what it asks. So the number of those that work is what protects the person, and the
/// one for an hour only ends a loop of short ones.
const MOST: i64 = 10;
/// How many may work at the same time when the person chose nothing, and the most that they can choose.
pub const AT_ONCE: (u8, u8) = (4, 12);
const AT_ONCE_KEY: &str = "sessions at once";

/// The number that the person chose in the window, which `agentmind start` reads without one.
pub fn start_at_once(store: &Store, most: u8) -> Res<()> {
    let most = most.clamp(1, AT_ONCE.1);
    store.conn.execute("INSERT OR REPLACE INTO meta(key, value) VALUES (?1, ?2)", params![AT_ONCE_KEY, most])?;
    Ok(())
}

fn at_once(store: &Store) -> Res<usize> {
    let sql = "SELECT CAST(value AS INTEGER) FROM meta WHERE key = ?1";
    let chosen: Option<i64> = store.conn.query_row(sql, [AT_ONCE_KEY], |r| r.get(0)).optional()?;
    Ok(chosen.map_or(AT_ONCE.0.into(), |most| most.clamp(1, AT_ONCE.1.into()) as usize))
}

/// What an agent wants to begin, as it said it. The rest is what the person chose last for a new task.
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
pub struct Wanted {
    pub task: String,
    pub provider: Option<String>,
    pub account: Option<String>,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub mode: Option<String>,
    pub folder: Option<String>,
    pub project: Option<String>,
    pub worktree: Option<String>,
    pub device: Option<String>,
}

const NOT_YET: &str = "Your person is asked in the window of AgentMind whether this session may start, and has not answered yet. Nothing was \
started. When they say yes it starts by itself, and you get a message with its number. Go on with your work, and do not ask again.";

/// Leaves the question to the engine, which starts the session at once or after a click of the person.
pub fn start_session(store: &Store, caller: &Caller, wanted: &Wanted) -> Res<String> {
    let me = caller.session.filter(|me| store.about(&format!("session:{me}")).is_ok_and(|known| known.is_some()));
    let me =
        me.ok_or("AgentMind cannot tell which session you are, so nothing was started. Your person can start one.")?;
    store.conn.execute_batch(SCHEMA)?;
    crate::queue::check(&wanted.task)?;
    room(store, me)?;
    let known = is_known(store, caller);
    match approval(store, me, &What::Start(Box::new(wanted.clone())), caller, known)? {
        Some(said) => Ok(said?),
        None => Ok(NOT_YET.into()),
    }
}

/// The sessions that the person began or went on with in AgentMind, by the agent's own id. They are read also when their
/// agent is switched off for the import. The log forgets a start after two weeks, but a session that went on has a
/// follow-up.
pub fn begun_here(store: &Store) -> Res<HashSet<String>> {
    store.conn.execute_batch(SCHEMA)?;
    let sql = "SELECT session FROM follow_up WHERE computer IS NULL AND session <> ''
               UNION SELECT session FROM event WHERE what = ?1 AND session <> ''";
    let mut stmt = store.conn.prepare_cached(sql)?;
    let started = crate::log::What::Started.row().0;
    Ok(stmt.query_map([started], |r| r.get(0))?.collect::<Result<_, _>>()?)
}

/// `session` is the agent's own id of the one that starts others.
pub fn room(store: &Store, session: &str) -> Res<()> {
    store.conn.execute_batch(SCHEMA)?;
    let by = format!("session:{session}");
    let sql =
        "SELECT count(*) FROM follow_up WHERE told = ?1 AND began = 1 AND sender IS NULL AND at > unixepoch() - 3600";
    if store.conn.query_row(sql, [&by], |r| r.get::<_, i64>(0))? >= MOST {
        return Err(format!(
            "Limit reached: this session started {MOST} others in the last hour. Nothing was started."
        )
        .into());
    }
    let mut stmt = store.conn.prepare_cached(
        "SELECT session FROM follow_up WHERE told = ?1 AND began = 1 AND sender IS NULL AND at > unixepoch() - 7 * 86400",
    )?;
    let all = stmt.query_map([&by], |r| r.get::<_, String>(0))?.collect::<Result<Vec<_>, _>>()?;
    let mut works = 0;
    for one in all {
        works += usize::from(one.is_empty() || store.works(&format!("session:{one}"))?);
    }
    let most = at_once(store)?;
    if works >= most {
        return Err(format!("{works} sessions that you started still work, and {most} at the same time is what your person chose in Settings, General. Nothing was started. Wait until one is done, or give one of them the work with `tell`.").into());
    }
    Ok(())
}

/// Before the session begins: the number of the exchange, and the first words for the agent. `away` is another device.
pub fn begins(store: &Store, session: &str, task: &str, away: bool) -> Res<(i64, String)> {
    store.conn.execute_batch(SCHEMA)?;
    let id = format!("{TELL}{NUMBER}");
    let (by, name) = writer(store, Some(session), "", &id, false)?;
    let text = compose("Task", &name, task, &frame_of_task(&id))?;
    let tx = store.conn.unchecked_transaction()?;
    let sql = "INSERT INTO follow_up(session, text, told, status, back, began, at) VALUES ('', '', ?1, 'sending', 1, 1, unixepoch()) RETURNING id";
    let number: i64 = tx.query_row(sql, [&by], |r| r.get(0))?;
    tx.execute("UPDATE follow_up SET thread = 'tell:' || id, mark = 'tell:' || id WHERE id = ?1", [number])?;
    tx.commit()?;
    let text = text.replace(NUMBER, &number.to_string());
    Ok((number, if away { text } else { runs_here(text) }))
}

/// `node` is the new session as the graph here knows it, with `session:`. None when it did not begin.
pub fn began(store: &Store, number: i64, node: Option<&str>) -> Res<()> {
    let Some(node) = node else {
        store.conn.execute("DELETE FROM follow_up WHERE id = ?1 AND session = ''", [number])?;
        return Ok(());
    };
    let computer = store.owner(node)?.map(|(computer, ..)| computer);
    let sql = "UPDATE follow_up SET session = ?2, computer = ?3, status = 'sent' WHERE id = ?1";
    store.conn.execute(sql, params![number, node.trim_start_matches("session:"), computer])?;
    Ok(())
}

/// The same on the device where it began, for a task that an agent on the device `sender` gave.
pub(crate) fn began_here(store: &Store, session: &str, sender: &Peer, text: &str) -> Res<()> {
    let Some((name, _)) = sent_by("Task", text) else { return Ok(()) };
    let (Some((_, Some(id))), Some((mark, Mark { way: Way::Begins, .. }))) = (teller(name), Mark::of(name)) else {
        return Ok(());
    };
    store.conn.execute_batch(SCHEMA)?;
    let sql = "INSERT INTO follow_up(session, text, sender, told, status, thread, mark, began, at)
               VALUES (?1, '', ?2, ?3, 'sent', ?4 || '@' || ?2, ?4, 1, unixepoch())";
    store.conn.execute(sql, params![session, sender.id, store.theirs(&sender.id, id)?, mark])?;
    Ok(())
}

/// The sessions that others started, with `session:`, each with the one that did. What AgentMind began itself, it knows
/// better than the record of Claude's app.
pub fn starters(store: &Store) -> Res<HashMap<String, String>> {
    known_starters(store, true)
}

/// Whether the session `by` began this one, both with `session:`. A title alone is not enough.
pub(crate) fn surely_began(store: &Store, by: &str, node: &str) -> Res<bool> {
    Ok(known_starters(store, false)?.get(node).is_some_and(|one| one == by))
}

fn known_starters(store: &Store, guess: bool) -> Res<HashMap<String, String>> {
    store.conn.execute_batch(SCHEMA)?;
    let sql = "SELECT 'session:' || session, told FROM follow_up WHERE began = 1 AND session <> '' AND told <> ''";
    let mut stmt = store.conn.prepare_cached(sql)?;
    let mut all = store.app_starters(guess)?;
    for own in stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))? {
        all.extend([own?]);
    }
    Ok(all)
}

/// The sessions for which the person said "Always": they start others without a question, but never without checks.
pub fn always(store: &Store) -> Res<HashSet<String>> {
    let mut stmt = store.conn.prepare_cached("SELECT substr(key, 8) FROM meta WHERE key LIKE 'starts:%'")?;
    Ok(stmt.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?)
}

pub fn set_always(store: &Store, session: &str, on: bool) -> Res<()> {
    let key = format!("starts:{session}");
    if on {
        store.set_meta(&key, "1")?;
    } else {
        store.conn.execute("DELETE FROM meta WHERE key = ?1", [key])?;
    }
    Ok(())
}

/// For `tell_begun`, when the agent waited no more.
pub const BEGUN: &str = "Your person said yes. This session has begun with the task that you gave.";

/// The agent that gave the task hears from the new session that it began.
pub fn tell_begun(store: &Store, number: i64, words: &str) -> Res<()> {
    let sql = "SELECT session FROM follow_up WHERE id = ?1";
    let Some(session) = store.conn.query_row(sql, [number], |r| r.get::<_, String>(0)).optional()? else {
        return Ok(());
    };
    crate::exchange::says(store, &session, &format!("{TELL}{number}"), words)
}

#[cfg(test)]
mod tests;
