//! The direct line to Claude Code: AgentMind runs `claude -p` itself for each task that it starts and each finished session
//! that it goes on with (ADR 0028). Each session has a program of its own. It lives as long as the session works and a
//! little longer. After that, or after AgentMind ended, it is a finished session that goes on with the next follow-up.

mod cut_off;
mod now;
mod session;

use super::account::REFUSED_THERE;
use crate::delivery::{change, set_status};
use crate::silent::CONTINUE;
use crate::{Agent, Command, LiveSession, Res, SCHEMA, Tell, note_of};
use agentmind::live::{Answer, Did, now};
use agentmind::store::{Store, held};
use agentmind::turns::{self, Why};
pub use cut_off::go_on;
use now::Note;
use rusqlite::{OptionalExtension, params};
pub use session::{Opens, Rights, Session, in_mode};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::RecvTimeoutError;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// How long Claude Code may wait for its server without a word, in seconds. Only a test changes it.
#[doc(hidden)]
pub static SILENCE: AtomicU64 = AtomicU64::new(10 * 60);
const SILENT: &str = "Claude sent nothing for 10 minutes.";

/// The sessions whose programs run.
static OURS: Mutex<BTreeMap<String, Arc<Session>>> = Mutex::new(BTreeMap::new());

pub fn ours(session: &str) -> Option<Arc<Session>> {
    held(&OURS).get(session).filter(|session| !session.gone()).cloned()
}

/// Whether AgentMind runs this session itself.
pub fn has(session: &str) -> bool {
    ours(session).is_some()
}

pub fn keep(session: &Arc<Session>) {
    held(&OURS).insert(session.id.clone(), session.clone());
}

/// Ends the program of a session, and forgets a turn that was cut off.
pub fn end(data: &Path, session: &str) {
    let open = held(&OURS).remove(session);
    if let Some(open) = open {
        open.close();
    }
    cut_off::over(data, session);
}

/// Ends every program, when AgentMind ends. A turn that runs goes on at the next start.
pub fn end_all() {
    let all = std::mem::take(&mut *held(&OURS));
    std::thread::scope(|scope| all.values().for_each(|session| drop(scope.spawn(|| session.close()))));
}

/// The sessions that AgentMind runs, with the processes of their programs.
pub fn programs() -> Vec<(String, u64)> {
    held(&OURS).values().filter_map(|session| Some((session.id.clone(), session.pid()?))).collect()
}

/// The sessions that AgentMind runs. Also ends the programs that nobody needs any more, and those that are silent.
/// `elsewhere` are the processes of Claude Code that have a session open.
pub fn sessions(store: &Store, elsewhere: &[(String, u64)]) -> Res<Vec<LiveSession>> {
    let all: Vec<_> = held(&OURS).values().cloned().collect();
    let mut live = Vec::new();
    for session in all {
        session.gives_up(Duration::from_secs(SILENCE.load(Ordering::Relaxed)));
        // The person opened it in a window of their own. Two must not write into it.
        let taken = !session.busy() && elsewhere.iter().any(|(id, pid)| *id == session.id && !session.is(*pid));
        if taken || session.rests() {
            session.close();
        }
        let gone = session.gone(); // Before its last notes are taken.
        settle(store, &session)?;
        if gone {
            let mut ours = held(&OURS);
            if ours.get(&session.id).is_some_and(|now| Arc::ptr_eq(now, &session)) {
                ours.remove(&session.id);
            }
        } else {
            live.push(session.live());
        }
    }
    Ok(live)
}

/// Takes what the program of a session said into the graph.
pub fn settle(store: &Store, session: &Session) -> Res<()> {
    let notes = session.notes();
    if !notes.is_empty() {
        store.conn.execute_batch(SCHEMA)?;
    }
    let row = |key: &str| -> rusqlite::Result<Option<i64>> {
        let sql = "SELECT id FROM follow_up WHERE session = ?1 AND key = ?2 AND status IN ('sending', 'given') ORDER BY id DESC LIMIT 1";
        store.conn.query_row(sql, params![session.id, key], |row| row.get(0)).optional()
    };
    for note in notes {
        match note {
            Note::Read(key) => {
                if let Some(row) = row(&key)? {
                    set_status(store, &session.id, row, "sent")?;
                }
            }
            Note::Back(key) => {
                if let Some(row) = row(&key)? {
                    // Claude Code knows the old name, and would take it for one that it has.
                    store.conn.execute("UPDATE follow_up SET key = NULL WHERE id = ?1", [row])?;
                    set_status(store, &session.id, row, "waiting")?;
                }
            }
            Note::Log(what, why) => note_of(&store.conn, Some(Agent::Claude), &session.id, what, &why),
            Note::Unread(key) => {
                if let Some(row) = row(&key)? {
                    set_status(store, &session.id, row, "waiting")?;
                }
            }
            Note::Failed => change(store, &session.id, |db| turns::stops(db, &session.id, Why::Error))?,
            Note::Refused(words) => cut_off::says(store, &session.id, &words, Some(REFUSED_THERE))?,
            Note::Silent(unread) => match unread.map(|key| row(&key)).transpose()?.flatten() {
                Some(row) => {
                    set_status(store, &session.id, row, &format!("failed: {SILENT}"))?;
                    change(store, &session.id, |db| turns::stops(db, &session.id, Why::Error))?;
                }
                None => cut_off::says(store, &session.id, CONTINUE, Some(SILENT))?,
            },
        }
    }
    Ok(())
}

/// As `messaging::listen`.
pub fn listen(session: &str, tell: &mut Tell) -> Res<bool> {
    let Some(session) = ours(session) else { return Ok(false) };
    let (so_far, news) = session.join();
    drop(session);
    if !std::iter::once((Did::Rested, now())).chain(so_far).all(|did| tell(Some(did))) {
        return Ok(true);
    }
    loop {
        let on = match news.recv_timeout(Duration::from_secs(1)) {
            Ok(did) => tell(Some(did)),
            Err(RecvTimeoutError::Timeout) => tell(None),
            Err(RecvTimeoutError::Disconnected) => return Ok(false), // Its program has ended.
        };
        if !on {
            return Ok(true);
        }
    }
}

/// Ends the turn with this name. False when it was over before.
pub fn stop(session: &str, turn: &str) -> Res<bool> {
    ours(session).map_or(Ok(false), |session| session.stop(turn))
}

pub fn permit(session: &str, id: &str, answer: &Answer) -> Res<()> {
    ours(session).ok_or("This session is closed.")?.permit(id, answer)
}

pub fn commands(session: &str) -> Vec<Command> {
    ours(session).map(|session| session.commands()).unwrap_or_default()
}
