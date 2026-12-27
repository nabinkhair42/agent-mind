//! Sessions whose agent took a message and never answered, whoever wrote it and wherever.

use super::delivery::change;
use super::log::NO_ANSWER;
use super::queue::check;
use super::{Res, SCHEMA};
use agentmind::store::{BODY, Store};
use agentmind::team::writer;
use rusqlite::params;

pub(super) const CONTINUE: &str = "Continue";
/// An agent that is free and has not answered for so long will not, although it took the words. In seconds.
pub(super) const QUIET: i64 = 300;

/// What a session does, as far as its agent said it.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Does {
    /// It is at it, or waits for its person.
    Works,
    /// It is open and has nothing to do.
    Rests,
    Closed,
    /// Its agent does not say it, or did not answer.
    Unknown,
}

/// Puts the last message of each session that got no answer into its queue as one that failed, so its person sees why and
/// can send it again. `resets` says that `go_on_after_reset` looks after those that ran out of credit.
///
/// A closed session counts only when AgentMind gave it the message: the others were closed by their person.
pub fn tell_silent(store: &Store, resets: bool, does: impl Fn(&str) -> Does) -> Res<()> {
    let db = &store.conn;
    db.execute_batch(SCHEMA)?;
    // The agent answered after all, or its person went on.
    db.execute(
        "DELETE FROM follow_up WHERE status = 'failed: ' || ?1 AND EXISTS (
           SELECT 1 FROM edge e WHERE e.dst = 'session:' || session AND e.rel = 'said_in' AND e.at > arrived)",
        [NO_ANSWER],
    )?;
    let sql = "WITH s AS (SELECT id, substr(id, 9) AS session, at, (SELECT e.src FROM edge e WHERE e.dst = node.id AND e.rel = 'said_in' ORDER BY e.at DESC LIMIT 1) AS last
                 FROM node WHERE kind = 'session' AND id NOT LIKE 'session:@%'
                   AND at BETWEEN strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '-1 day') AND strftime('%Y-%m-%dT%H:%M:%fZ', 'now', -?1 || ' seconds'))
               SELECT s.session, m.body, e.at, EXISTS (SELECT 1 FROM follow_up f WHERE f.session = s.session AND f.status = 'sent' AND f.claimed_at > unixepoch(e.at) - 600)
                   OR EXISTS (SELECT 1 FROM event x WHERE x.session = s.session AND x.what = 'started' AND x.at > unixepoch(e.at) - 600)
               FROM s JOIN node m ON m.id = s.last AND m.label = 'user' JOIN edge e ON e.src = m.id AND e.rel = 'said_in' AND e.dst = s.id
               WHERE e.at < strftime('%Y-%m-%dT%H:%M:%fZ', 'now', -?1 || ' seconds')
                 AND NOT EXISTS (SELECT 1 FROM turn t WHERE t.session = s.session AND (t.paused >= e.at OR ?2 AND t.paused IS NOT NULL AND t.why = 'credit'))
                 AND NOT EXISTS (SELECT 1 FROM turn_time t WHERE t.owner = s.id AND t.exact AND t.ended >= e.at)
                 AND NOT EXISTS (SELECT 1 FROM follow_up f WHERE f.session = s.session AND (f.status IN ('waiting', 'sending', 'given') OR f.status LIKE 'failed%'))
                 AND NOT EXISTS (SELECT 1 FROM event x WHERE x.session = s.session AND x.what = 'no_answer' AND x.at >= unixepoch(s.at))";
    let rows: Vec<(String, String, String, bool)> = db
        .prepare_cached(sql)?
        .query_map(params![QUIET, resets], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
        .collect::<Result<_, _>>()?;
    for (session, body, at, ours) in rows {
        let silent = match does(&session) {
            Does::Rests => true,
            Does::Closed => ours,
            Does::Works | Does::Unknown => false,
        };
        if silent && store.stands(&format!("session:{session}"))? {
            give_up(store, &session, if whole(&body) { &body } else { CONTINUE }, "", Some(&at))?;
        }
    }
    Ok(())
}

/// Whether these are the words as their person wrote them. The graph leaves out secrets and pictures and cuts what is long,
/// and what somebody else wrote never goes as the words of the person here.
fn whole(body: &str) -> bool {
    body.len() < BODY
        && !body.contains("[secret removed: ")
        && !body.contains("[Picture")
        && writer(body).0.is_none()
        && check(body).is_ok()
}

/// `at` is when the agent wrote the message down.
pub(super) fn give_up(store: &Store, session: &str, words: &str, why: &str, at: Option<&str>) -> Res<()> {
    change(store, session, |db| {
        let sql = "INSERT INTO follow_up(session, text, at, status, arrived) VALUES (?1, ?2, unixepoch(), 'failed: ' || ?3 || ?4, ?5)";
        db.execute(sql, params![session, words, why, NO_ANSWER, at])
    })?;
    Ok(())
}
