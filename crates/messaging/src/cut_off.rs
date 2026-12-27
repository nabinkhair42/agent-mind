//! Turns that ended with their program, because AgentMind quit or something crashed. A small file says that a turn runs, and
//! how often it was begun again without an answer. One that is there without a program goes on with "Continue". The agents of
//! ADR 0022 take no id with a message, so there the person says it.

use crate::claude::look_again;
use crate::delivery::{change, confirm, read, set_status, source};
use crate::line;
use crate::silent::CONTINUE;
use crate::{Agent, Res, SCHEMA, is_id};
use agentmind::store::Store;
use agentmind::turns::{self, Why};
use rusqlite::OptionalExtension;
use std::path::{Path, PathBuf};

/// So often in a row, without an answer in between.
const TRIES: u32 = 3;
const CUT: &str = "This was cut off when AgentMind ended.";
const ENOUGH: &str = "This was cut off three times and got no answer. Open the session to go on.";

fn folder(data: &Path, agent: Agent) -> PathBuf {
    data.join(format!("{}-line", agent.name()))
}

/// A turn runs. `answered` says that the agent answered in it, so the tries before it count no more.
pub fn runs(data: &Path, agent: Agent, session: &str, answered: bool) {
    let file = folder(data, agent).join(session);
    if answered || !file.exists() {
        let _ = std::fs::create_dir_all(folder(data, agent)).and_then(|()| std::fs::write(file, "0"));
    }
}

/// It has ended, or nobody wants it to go on.
pub fn over(data: &Path, agent: Agent, session: &str) {
    let _ = std::fs::remove_file(folder(data, agent).join(session));
}

/// Whether the last turn in a transcript came to its end, also in a program of the person. Only Codex writes that down.
fn done(store: &Store, session: &str) -> Res<bool> {
    let sql = "SELECT EXISTS (SELECT 1 FROM turn WHERE session = ?1 AND started <> '' AND ended >= started AND paused IS NULL)";
    Ok(store.conn.query_row(sql, [session], |r| r.get(0))?)
}

/// Lets each turn go on that was cut off. Words that the agent has not written down go again. Should Claude Code have them
/// after all, it knows them by their id. Else what waits for the session anyway goes in place of our word. `elsewhere` says
/// that the person has a session open in a program of their own, so it is theirs to go on.
pub fn go_on(
    store: &Store,
    own: &mut Option<Store>,
    data: &Path,
    agent: Agent,
    elsewhere: impl Fn(&str) -> bool,
) -> Res<()> {
    let files = std::fs::read_dir(folder(data, agent)).into_iter().flatten().flatten();
    for session in files.filter_map(|file| file.file_name().into_string().ok()).filter(|name| is_id(name)) {
        // The reader has not found a new session yet.
        if line::ours(&session).is_some_and(|line| line.live().busy == Some(true)) || source(store, &session)?.is_none()
        {
            continue;
        }
        if elsewhere(&session) {
            over(data, agent, &session);
            continue;
        }
        let sql = "SELECT EXISTS (SELECT 1 FROM follow_up WHERE session = ?1 AND computer IS NULL AND status IN ('waiting', 'sending'))";
        if store.conn.query_row(sql, [&session], |r| r.get(0))? {
            continue;
        }
        // Nobody took its last notes when AgentMind ended, so its transcript says how far it came.
        read(store, own, &session)?;
        confirm(store)?;
        if done(store, &session)? || !store.stands(&format!("session:{session}"))? {
            over(data, agent, &session);
            continue;
        }
        // Codex wrote down that the turn broke off, as after a stop. The person did not stop it.
        turns::speaks(&store.conn, &session)?;
        let sql = "SELECT id FROM follow_up WHERE session = ?1 AND computer IS NULL AND status = 'given' ORDER BY id DESC LIMIT 1";
        let given: Option<i64> = store.conn.query_row(sql, [&session], |r| r.get(0)).optional()?;
        let file = folder(data, agent).join(&session);
        let tries: u32 = std::fs::read_to_string(&file).ok().and_then(|text| text.trim().parse().ok()).unwrap_or(0);
        let asks = !matches!(agent, Agent::Claude | Agent::Codex);
        let (enough, why) = if asks { (true, CUT) } else { (tries >= TRIES, ENOUGH) };
        if enough {
            over(data, agent, &session);
        } else {
            std::fs::write(file, (tries + 1).to_string())?;
        }
        match given {
            Some(row) if enough => set_status(store, &session, row, &format!("failed: {why}"))?,
            Some(row) => {
                look_again(&session);
                set_status(store, &session, row, "waiting")?;
            }
            None => says(store, &session, CONTINUE, enough.then_some(why))?,
        }
    }
    Ok(())
}

/// A turn failed. The words that the conversation does not have, or else our own, stand there as failed.
pub fn fails(store: &Store, session: &str, row: Option<i64>, why: &str) -> Res<()> {
    let Some(row) = row else { return says(store, session, CONTINUE, Some(why)) };
    set_status(store, session, row, &format!("failed: {why}"))?;
    change(store, session, |db| turns::stops(db, session, Why::Error))
}

/// Puts words into the queue of a session. With `why` they stand there as failed, so that the person sees it and can send
/// them again.
pub fn says(store: &Store, session: &str, words: &str, why: Option<&str>) -> Res<()> {
    store.conn.execute_batch(SCHEMA)?;
    let status = why.map_or("waiting".into(), |why| format!("failed: {why}"));
    change(store, session, |db| {
        let sql = "INSERT INTO follow_up(session, text, at, status) VALUES (?1, ?2, unixepoch(), ?3)";
        db.execute(sql, [session, words, &status])?;
        if why.is_some() { turns::stops(db, session, Why::Error) } else { Ok(()) }
    })
}
