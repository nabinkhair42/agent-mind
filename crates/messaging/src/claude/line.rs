//! The direct line to Claude Code: AgentMind runs `claude -p` itself for each task that it starts and each finished session
//! that it goes on with (ADR 0028). Each session has a program of its own. It lives as long as the session works and a
//! little longer. After that, or after AgentMind ended, it is a finished session that goes on with the next follow-up.

mod now;
mod session;

use super::account::REFUSED_THERE;
use crate::delivery::{change, given, set_status};
use crate::line::{self, Line as _};
use crate::{Agent, LiveSession, Res, SCHEMA, cut_off, note_of};
use agentmind::store::Store;
use agentmind::turns::{self, Why};
use now::Note;
pub use session::{Opens, Rights, Session, in_mode};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

/// How long Claude Code may wait for its server without a word, in seconds. Only a test changes it.
#[doc(hidden)]
pub static SILENCE: AtomicU64 = AtomicU64::new(10 * 60);
const SILENT: &str = "Claude sent nothing for 10 minutes.";
const UNREACHED: &str = "Claude Code could not reach its server. Look at your connection, then send this.";

pub fn ours(session: &str) -> Option<Arc<Session>> {
    line::own(session)
}

/// The sessions that AgentMind runs, with the processes of their programs.
pub fn programs() -> Vec<(String, u64)> {
    line::all::<Session>().iter().filter_map(|session| Some((session.id.clone(), session.pid()?))).collect()
}

/// The sessions that AgentMind runs. Also ends those that are silent. `elsewhere` are the processes of Claude Code that have a
/// session open.
pub fn sessions(store: &Store, elsewhere: &[(String, u64)]) -> Res<Vec<LiveSession>> {
    for session in line::all::<Session>() {
        session.gives_up(Duration::from_secs(SILENCE.load(Ordering::Relaxed)));
        // The person opened it in a window of their own. Two must not write into it.
        if !session.busy() && elsewhere.iter().any(|(id, pid)| *id == session.id && !session.is(*pid)) {
            session.close();
        }
    }
    line::sessions(store, Agent::Claude)
}

/// Takes what the program of a session said into the graph.
fn settle(store: &Store, session: &Session) -> Res<()> {
    let notes = session.notes();
    if !notes.is_empty() {
        store.conn.execute_batch(SCHEMA)?;
    }
    let row = |key: &str| given(store, &session.id, key);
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
            Note::Unreached => cut_off::fails(store, &session.id, None, UNREACHED)?,
            Note::Refused(words) => cut_off::says(store, &session.id, &words, Some(REFUSED_THERE))?,
            Note::Silent(unread) => {
                let row = unread.map(|key| row(&key)).transpose()?.flatten();
                cut_off::fails(store, &session.id, row, SILENT)?;
            }
        }
    }
    Ok(())
}
