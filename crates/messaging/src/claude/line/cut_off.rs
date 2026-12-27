//! Turns that ended with their program, because AgentMind quit or something crashed. A small file says that a turn runs, and
//! how often it was begun again without an answer. One that is there without a program goes on with "Continue".

use super::ours;
use crate::claude::look_again;
use crate::delivery::{change, set_status, source};
use crate::{Res, SCHEMA, is_id};
use agentmind::store::Store;
use agentmind::turns::{self, Why};
use rusqlite::OptionalExtension;
use std::path::{Path, PathBuf};

pub const WORDS: &str = "Continue";
/// So often in a row, without an answer in between.
const TRIES: u32 = 3;
const ENOUGH: &str = "This was cut off three times and got no answer. Open the session to go on.";

fn folder(data: &Path) -> PathBuf {
    data.join("claude-line")
}

/// A turn runs. `answered` says that Claude answered in it, so the tries before it count no more.
pub fn runs(data: &Path, session: &str, answered: bool) {
    let file = folder(data).join(session);
    if answered || !file.exists() {
        let _ = std::fs::create_dir_all(folder(data)).and_then(|()| std::fs::write(file, "0"));
    }
}

/// It has ended, or nobody wants it to go on.
pub fn over(data: &Path, session: &str) {
    let _ = std::fs::remove_file(folder(data).join(session));
}

/// Lets each turn go on that was cut off. Words that Claude Code has not written down go again: should it have them after all, it
/// knows them by their id. Else what waits for the session anyway goes in place of our word.
pub fn go_on(store: &Store, data: &Path) -> Res<()> {
    let files = std::fs::read_dir(folder(data)).into_iter().flatten().flatten();
    for session in files.filter_map(|file| file.file_name().into_string().ok()).filter(|name| is_id(name)) {
        // The reader has not found a new session yet.
        if ours(&session).is_some_and(|session| session.busy()) || source(store, &session)?.is_none() {
            continue;
        }
        let sql = "SELECT EXISTS (SELECT 1 FROM follow_up WHERE session = ?1 AND computer IS NULL AND status IN ('waiting', 'sending'))";
        if store.conn.query_row(sql, [&session], |r| r.get(0))? {
            continue;
        }
        if !store.stands(&format!("session:{session}"))? {
            over(data, &session);
            continue;
        }
        let sql = "SELECT id FROM follow_up WHERE session = ?1 AND computer IS NULL AND status = 'given' ORDER BY id DESC LIMIT 1";
        let given: Option<i64> = store.conn.query_row(sql, [&session], |r| r.get(0)).optional()?;
        let file = folder(data).join(&session);
        let tries: u32 = std::fs::read_to_string(&file).ok().and_then(|text| text.trim().parse().ok()).unwrap_or(0);
        let enough = tries >= TRIES;
        if enough {
            over(data, &session);
        } else {
            std::fs::write(file, (tries + 1).to_string())?;
        }
        match given {
            Some(row) if enough => set_status(store, &session, row, &format!("failed: {ENOUGH}"))?,
            Some(row) => {
                look_again(&session);
                set_status(store, &session, row, "waiting")?;
            }
            None => says(store, &session, WORDS, enough.then_some(ENOUGH))?,
        }
    }
    Ok(())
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
