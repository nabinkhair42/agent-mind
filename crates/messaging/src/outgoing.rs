//! Follow-ups on their way to other computers, and what is known about them there.

use super::delivery::change;
use super::queue::{GONE, check, chosen, kept, numbered, order};
use super::{Outcome, Outgoing, Res, SCHEMA};
use crate::delivery::UNSURE;
use agentmind::models::Choice;
use agentmind::store::Store;
use rusqlite::{OptionalExtension, Transaction, TransactionBehavior, params};

/// Saves a follow-up for a session on another computer of the team. It goes out when that computer can be reached.
/// `session` is the graph's id without `session:`, as in `@2/<id>`.
pub fn enqueue_to(store: &Store, session: &str, text: &str, choice: &Choice) -> Res<i64> {
    insert_to(store, session, text, choice, None)
}

pub(super) fn insert_to(store: &Store, session: &str, text: &str, choice: &Choice, told: Option<&str>) -> Res<i64> {
    check(text)?;
    let choice = kept(choice)?;
    store.conn.execute_batch(SCHEMA)?;
    let (computer, name, _) =
        store.owner(&format!("session:{session}"))?.ok_or("That session is not on another computer.")?;
    let saved = change(store, session, |db| {
        // Checked in the same step, because the computer can be removed at this very moment.
        let sql = "INSERT INTO follow_up(session, text, computer, choice, told, request, at) SELECT ?1, ?2, ?3, ?4, ?5, lower(hex(randomblob(32))), unixepoch()
                   WHERE EXISTS (SELECT 1 FROM computer WHERE id = ?3 AND NOT removed) RETURNING id";
        let text = if told.is_some() { numbered(db, text)? } else { text.into() };
        db.query_row(sql, params![session, text, computer, choice, told], |r| r.get(0)).optional()
    })?;
    saved.ok_or_else(|| format!("{name} is no longer in the team.").into())
}

/// The computers that follow-ups wait for.
pub fn awaited(store: &Store) -> Res<Vec<String>> {
    store.conn.execute_batch(SCHEMA)?;
    let mut stmt = store.conn.prepare_cached(
        "SELECT DISTINCT computer FROM follow_up WHERE status IN ('waiting', 'sending') AND computer IS NOT NULL",
    )?;
    Ok(stmt.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?)
}

/// Takes the first follow-up for a computer: one that waits, or one that may have arrived already. Nothing behind it goes
/// before it. Only one engine runs for each graph, so nobody else takes it too.
pub fn next_for(store: &Store, computer: &str) -> Res<Option<Outgoing>> {
    store.conn.execute_batch(SCHEMA)?;
    fail_old(store)?;
    let tx = Transaction::new_unchecked(&store.conn, TransactionBehavior::Immediate)?;
    let sql = "SELECT id, session, text, request, status = 'sending', choice FROM (SELECT * FROM follow_up
                 WHERE computer = ?1 AND status IN ('waiting', 'sending') ORDER BY coalesce(place, id) LIMIT 1) WHERE coalesce(held, 0) <= unixepoch()";
    let next = tx.query_row(sql, [computer], |r| {
        let session: String = r.get(1)?;
        let session = session.split_once('/').map_or(session.as_str(), |(_, there)| there).into();
        Ok(Outgoing {
            id: r.get(0)?,
            session,
            text: r.get(2)?,
            request: r.get(3)?,
            again: r.get(4)?,
            choice: chosen(r.get(5)?),
        })
    });
    let next = next.optional()?;
    if let Some(next) = &next {
        // The time of the first try stays, because the other computer remembers the request from then on.
        tx.execute(
            "UPDATE follow_up SET status = 'sending', claimed_at = coalesce(claimed_at, unixepoch()) WHERE id = ?1",
            [next.id],
        )?;
    }
    tx.commit()?;
    Ok(next)
}

/// Records what became of a follow-up from `next_for`.
pub fn tried(store: &Store, sent: &Outgoing, outcome: &Outcome) -> Res<()> {
    let status = match outcome {
        Outcome::There => "there".to_string(),
        Outcome::Failed(why) => format!("failed: {why}"),
        Outcome::NotSent if !sent.again => "waiting".into(),
        // An earlier try may have arrived, so it is too late to change it.
        Outcome::NotSent | Outcome::Unsure => return Ok(()),
    };
    let sql = "UPDATE follow_up SET status = ?2, claimed_at = iif(?2 = 'waiting', NULL, claimed_at) WHERE id = ?1 AND status = 'sending'";
    store.conn.execute(sql, params![sent.id, status])?;
    Ok(())
}

/// The requests that another computer took, and whose end is not known yet. Not more than fit in one question.
pub fn unanswered(store: &Store, computer: &str) -> Res<Vec<String>> {
    store.conn.execute_batch(SCHEMA)?;
    let mut stmt = store.conn.prepare_cached(
        "SELECT request FROM follow_up WHERE computer = ?1 AND status = 'there' ORDER BY id LIMIT 100",
    )?;
    Ok(stmt.query_map([computer], |r| r.get(0))?.collect::<Result<_, _>>()?)
}

/// Records the end that another computer told: "sent", or "failed: <why>".
pub fn ended(store: &Store, computer: &str, request: &str, status: &str) -> Res<()> {
    let sql = "UPDATE follow_up SET status = ?3 WHERE computer = ?1 AND request = ?2 AND status = 'there'";
    store.conn.execute(sql, [computer, request, status])?;
    Ok(())
}

/// Notes whether one that another computer has went into the running turn there, and is not read yet.
pub fn joined(store: &Store, computer: &str, request: &str, joined: bool) -> Res<()> {
    let sql =
        "UPDATE follow_up SET now = ?3 WHERE computer = ?1 AND request = ?2 AND status = 'there' AND now IS NOT ?3";
    store.conn.execute(sql, params![computer, request, joined.then_some(1)])?;
    Ok(())
}

/// The status of a follow-up that a teammate sent here, or `joined` for one that the agent has for its running turn. None
/// when it was removed.
pub fn status_for(store: &Store, id: i64, sender: &str) -> Res<Option<String>> {
    let sql = "SELECT iif(status = 'given' AND now = 1, 'joined', status) FROM follow_up WHERE id = ?1 AND sender = ?2";
    Ok(store.conn.query_row(sql, params![id, sender], |r| r.get(0)).optional()?)
}

/// The follow-ups in one state.
#[derive(Debug, PartialEq)]
pub struct Standing {
    pub status: String,
    pub count: i64,
    /// The sum of their ids, so that it changes when another one takes the place of one.
    pub ids: i64,
}

/// Changes with everything that happens to a follow-up.
pub fn standing(store: &Store) -> Res<Vec<Standing>> {
    store.conn.execute_batch(SCHEMA)?;
    let mut stmt = store.conn.prepare_cached("SELECT status, count(*), sum(id) FROM follow_up GROUP BY status")?;
    let row = |r: &rusqlite::Row| Ok(Standing { status: r.get(0)?, count: r.get(1)?, ids: r.get(2)? });
    Ok(stmt.query_map([], row)?.collect::<Result<_, _>>()?)
}

/// The follow-ups from teammates and other agent sessions.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct FromTeammates {
    /// The id of the newest one.
    pub last: i64,
    pub count: i64,
    pub ended: i64,
    /// In a running turn, and not read yet.
    pub joined: i64,
}

/// Changes when a follow-up from a teammate or another agent session arrives, goes into a turn, ends or is removed.
pub fn from_teammates(store: &Store) -> Res<FromTeammates> {
    store.conn.execute_batch(SCHEMA)?;
    let sql = "SELECT coalesce(max(id), 0), count(*), count(*) FILTER (WHERE status = 'sent' OR status LIKE 'failed%'), count(*) FILTER (WHERE status = 'given' AND now = 1) FROM follow_up WHERE sender IS NOT NULL OR told IS NOT NULL";
    let row = |r: &rusqlite::Row| {
        Ok(FromTeammates { last: r.get(0)?, count: r.get(1)?, ended: r.get(2)?, joined: r.get(3)? })
    };
    Ok(store.conn.query_row(sql, [], row)?)
}

/// Another computer remembers a request for 7 days, so it can also not say later what became of it, and what may have arrived there must not go again after that. The day
/// less is for clocks that change. And what nobody could take for a week is probably no longer wanted, here too.
/// Returns how many failed.
pub fn fail_old(store: &Store) -> Res<usize> {
    let failed = store.conn.execute(
        &format!(
            "UPDATE follow_up SET status = CASE status WHEN 'sending' THEN '{UNSURE}'
               WHEN 'there' THEN 'failed: It has waited on that computer for 6 days, and can still arrive.'
               ELSE iif(computer IS NULL, 'failed: This session could not take it for 7 days.', 'failed: That computer could not be reached for 7 days.') END
             WHERE status = 'waiting' AND at < unixepoch() - {LONGEST}
               OR computer IS NOT NULL AND status IN ('sending', 'there') AND claimed_at < unixepoch() - 6 * 86400"
        ),
        [],
    )?;
    Ok(failed)
}

/// For a follow-up that waits on the other computer: its request, and the one it would then stand before there.
pub fn move_there(store: &Store, session: &str, id: i64, before: Option<i64>) -> Res<Option<(String, Option<String>)>> {
    store.conn.execute_batch(SCHEMA)?;
    let request = |id: i64| {
        store
            .conn
            .query_row("SELECT request FROM follow_up WHERE id = ?1 AND status = 'there'", [id], |r| r.get(0))
            .optional()
    };
    let Some(moved) = request(id)? else { return Ok(None) };
    let (order, _) = order(&store.conn, session, id, before, None)?.ok_or(GONE)?;
    let next = order.iter().skip_while(|other| **other != id).nth(1);
    Ok(Some((moved, next.map(|next| request(*next)).transpose()?.flatten())))
}

/// How long a follow-up waits here for another computer, in seconds.
pub(super) const LONGEST: i64 = 7 * 86400;
