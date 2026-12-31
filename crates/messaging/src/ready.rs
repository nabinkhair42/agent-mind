//! The program of a Claude Code session starts when the person begins to write to it, so that it is there at Enter
//! (issue 96). It gets no words and begins no turn, and ends after the usual rest.

use crate::delivery::source;
use crate::line::{self, Line as _};
use crate::{Agent, Homes, LiveSession, Res, check_session, claude};
use agentmind::store::{Store, held};
use agentmind::turns::PAUSED;
use std::collections::BTreeSet;
use std::sync::{Condvar, Mutex};

/// Programs that wait for words. The oldest goes first.
const MOST: usize = 2;
static WAITING: Mutex<Vec<String>> = Mutex::new(Vec::new());
static STARTING: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());
static STARTED: Condvar = Condvar::new();

/// True when a program started. An error says why none did. Can take as long as the agent takes to start.
pub fn ready(store: &Store, homes: &Homes, session: &str) -> Res<bool> {
    check_session(session)?;
    let Some((path, folder)) = source(store, session)? else { return Ok(false) };
    if Agent::of_source(&path) != Agent::Claude || claude::account::asks(session) || out_of_credit(store, session)? {
        return Ok(false);
    }
    // A message that went meanwhile starts it itself.
    let Some(_starts) = Starts::now(session) else { return Ok(false) };
    if line::has(session) {
        claude::line::ours(session).inspect(|session| session.awaits());
        return Ok(false);
    }
    // None while a window of Claude Code or its background has it.
    let Some(job) = claude::left(&homes.data, session)? else { return Ok(false) };
    make_room();
    claude::ready(store, &homes.data, &LiveSession::free(Agent::Claude, session, folder), job.as_ref())?;
    held(&WAITING).push(session.into());
    Ok(true)
}

fn make_room() {
    let old: Vec<_> = {
        let mut waiting = held(&WAITING);
        waiting.retain(|id| claude::line::ours(id).is_some_and(|session| session.unused()));
        let over = (waiting.len() + 1).saturating_sub(MOST);
        waiting.drain(..over).collect()
    };
    old.iter().filter_map(|id| claude::line::ours(id)).for_each(|session| {
        session.close();
    });
}

fn out_of_credit(store: &Store, session: &str) -> Res<bool> {
    let sql = format!("SELECT EXISTS (SELECT 1 FROM turn t WHERE t.session = ?1 AND t.why = 'credit' AND {PAUSED})");
    Ok(store.conn.prepare_cached(&sql)?.query_row([session], |r| r.get(0))?)
}

/// One start at a time for a session, so that two programs never write into it.
pub(crate) struct Starts(String);

impl Starts {
    /// None while another one starts.
    fn now(session: &str) -> Option<Self> {
        held(&STARTING).insert(session.into()).then(|| Self(session.into()))
    }

    /// After the other one.
    pub(crate) fn after(session: &str) -> Self {
        let starting = STARTED.wait_while(held(&STARTING), |all| all.contains(session));
        starting.unwrap_or_else(|e| e.into_inner()).insert(session.into());
        Self(session.into())
    }
}

impl Drop for Starts {
    fn drop(&mut self) {
        held(&STARTING).remove(&self.0);
        STARTED.notify_all();
    }
}
