//! Follow-ups on their way to other computers, and what is known about them there.

use super::delivery::change;
use super::queue::{GONE, check, check_typed, chosen, kept, numbered, order, room};
use super::{Outcome, Outgoing, Res, SCHEMA};
use crate::delivery::UNSURE;
use crate::exchange::Told;
use agentmind::models::Choice;
use agentmind::store::Store;
use rusqlite::{OptionalExtension, Transaction, TransactionBehavior, params};

/// `session` is the graph's id without `session:`, as in `@2/<id>`.
/// `key` as in `enqueue_keyed`. It stays on this computer: the other one, of any version, gets the same request as before
/// and gives the row a key of its own when it sends it.
pub fn enqueue_to(store: &Store, session: &str, text: &str, choice: &Choice, key: Option<&str>) -> Res<i64> {
    insert_to(store, session, text, choice, None, key)
}

pub(super) fn insert_to(
    store: &Store,
    session: &str,
    text: &str,
    choice: &Choice,
    told: Option<&Told>,
    key: Option<&str>,
) -> Res<i64> {
    if told.is_some() { check(text) } else { check_typed(text) }?;
    let choice = kept(choice)?;
    store.conn.execute_batch(SCHEMA)?;
    let (computer, name, _) =
        store.owner(&format!("session:{session}"))?.ok_or("That session is not on another computer.")?;
    let saved = change(store, session, |db| {
        // Checked in the same step, because the computer can be removed at this very moment.
        let sql = format!(
            "INSERT INTO follow_up(session, text, computer, choice, told, request, at, thread, mark, led, key)
               SELECT ?1, ?2, ?3, ?4, ?5, lower(hex(randomblob(32))), unixepoch(), ?6, ?7, ?8, ?9
               WHERE EXISTS (SELECT 1 FROM computer WHERE id = ?3 AND NOT removed) AND {} RETURNING id",
            room()
        );
        let (text, told) = numbered(db, text, told)?;
        let led = told.as_ref().is_some_and(|told| told.led);
        let (by, thread, mark) = told.map_or((None, None, None), |told| (Some(told.by), told.thread, told.mark));
        db.query_row(&sql, params![session, text, computer, choice, by, thread, mark, led, key], |r| r.get(0))
            .optional()
    })?;
    saved.ok_or_else(|| format!("{name} is no longer in the team.").into())
}

pub fn awaited(store: &Store) -> Res<Vec<String>> {
    store.conn.execute_batch(SCHEMA)?;
    let mut stmt = store.conn.prepare_cached(
        "SELECT DISTINCT computer FROM follow_up WHERE (status IN ('waiting', 'sending') OR status = 'there' AND now = 2) AND computer IS NOT NULL",
    )?;
    Ok(stmt.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?)
}

/// One that waits, or one that may have arrived already: nothing behind it goes before it. Only one engine runs for
/// each graph, so nobody else takes it too.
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

pub fn tried(store: &Store, sent: &Outgoing, outcome: &Outcome) -> Res<()> {
    let status = match outcome {
        Outcome::There => "there".to_string(),
        Outcome::Failed(why) => format!("failed: {}", agentmind::turns::plain(why)),
        Outcome::NotSent if !sent.again => "waiting".into(),
        // An earlier try may have arrived, so it is too late to change it.
        Outcome::NotSent | Outcome::Unsure => return Ok(()),
    };
    // A 2 in `now` means that its computer has it and has not heard yet that it goes into the running turn.
    let sql = "UPDATE follow_up SET status = ?2, claimed_at = iif(?2 = 'waiting', NULL, claimed_at), now = iif(?2 = 'there' AND now = 1, 2, now)
               WHERE id = ?1 AND status = 'sending'";
    store.conn.execute(sql, params![sent.id, status])?;
    Ok(())
}

pub fn unanswered(store: &Store, computer: &str) -> Res<Vec<String>> {
    store.conn.execute_batch(SCHEMA)?;
    let mut stmt = store
        .conn
        .prepare_cached("SELECT request FROM follow_up WHERE computer = ?1 AND status = 'there' ORDER BY id")?;
    Ok(stmt.query_map([computer], |r| r.get(0))?.collect::<Result<_, _>>()?)
}

/// `status` is "sent", or "failed: <why>".
pub fn ended(store: &Store, computer: &str, request: &str, status: &str) -> Res<()> {
    let sql = "UPDATE follow_up SET status = ?3 WHERE computer = ?1 AND request = ?2 AND status = 'there'";
    store.conn.execute(sql, [computer, request, status])?;
    Ok(())
}

/// It went into the running turn there, and is not read yet. That it waits is no news while that computer has to hear of
/// Send now.
pub fn joined(store: &Store, computer: &str, request: &str, joined: bool) -> Res<()> {
    let sql = "UPDATE follow_up SET now = ?3 WHERE computer = ?1 AND request = ?2 AND status = 'there' AND now IS NOT ?3 AND (?3 = 1 OR now IS NOT 2)";
    store.conn.execute(sql, params![computer, request, joined.then_some(1)])?;
    Ok(())
}

/// Its request, once that computer has one that is to go into the running turn there.
pub fn now_there(store: &Store, id: i64) -> Res<Option<String>> {
    let sql = "SELECT request FROM follow_up WHERE id = ?1 AND now = 1 AND status = 'there'";
    Ok(store.conn.query_row(sql, [id], |r| r.get(0)).optional()?)
}

/// The requests that this computer has, and for which it has not heard yet that they go into the running turn.
pub fn unsaid_now(store: &Store, computer: &str) -> Res<Vec<String>> {
    let sql = "SELECT request FROM follow_up WHERE computer = ?1 AND now = 2 AND status = 'there' ORDER BY coalesce(place, id)";
    let mut stmt = store.conn.prepare_cached(sql)?;
    Ok(stmt.query_map([computer], |r| r.get(0))?.collect::<Result<_, _>>()?)
}

/// That computer heard it, and took it or not.
pub fn said_now(store: &Store, computer: &str, request: &str, took: bool) -> Res<()> {
    let sql = "UPDATE follow_up SET now = ?3 WHERE computer = ?1 AND request = ?2 AND now = 2";
    store.conn.execute(sql, params![computer, request, took.then_some(1)])?;
    Ok(())
}

/// `joined` for one that the agent has for its running turn.
pub fn status_for(store: &Store, id: i64, sender: &str) -> Res<Option<String>> {
    let sql = "SELECT iif(status = 'given' AND now = 1, 'joined', iif(status = 'kept', 'sent', status)) FROM follow_up WHERE id = ?1 AND sender = ?2";
    Ok(store.conn.query_row(sql, params![id, sender], |r| r.get(0)).optional()?)
}

#[derive(Debug, PartialEq)]
pub struct Standing {
    pub status: String,
    pub count: i64,
    /// The sum of their ids, so that it changes when another one takes the place of one.
    pub ids: i64,
}

pub fn standing(store: &Store) -> Res<Vec<Standing>> {
    store.conn.execute_batch(SCHEMA)?;
    let mut stmt = store.conn.prepare_cached("SELECT status, count(*), sum(id) FROM follow_up GROUP BY status")?;
    let row = |r: &rusqlite::Row| Ok(Standing { status: r.get(0)?, count: r.get(1)?, ids: r.get(2)? });
    Ok(stmt.query_map([], row)?.collect::<Result<_, _>>()?)
}

#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct FromTeammates {
    pub last: i64,
    pub count: i64,
    pub ended: i64,
    pub joined: i64,
}

pub fn from_teammates(store: &Store) -> Res<FromTeammates> {
    store.conn.execute_batch(SCHEMA)?;
    let sql = "SELECT coalesce(max(id), 0), count(*), count(*) FILTER (WHERE status IN ('sent', 'kept') OR status LIKE 'failed%'), count(*) FILTER (WHERE status = 'given' AND now = 1) FROM follow_up WHERE sender IS NOT NULL OR told IS NOT NULL";
    let row = |r: &rusqlite::Row| {
        Ok(FromTeammates { last: r.get(0)?, count: r.get(1)?, ended: r.get(2)?, joined: r.get(3)? })
    };
    Ok(store.conn.query_row(sql, [], row)?)
}

/// Another computer remembers a request for 7 days, and what may be there must not go again after that. The day less is
/// for clocks that change. What nobody could take for a week is probably no longer wanted, here too.
pub fn fail_old(store: &Store) -> Res<usize> {
    // Until then the session that asked can read them.
    store.conn.execute(
        &format!("UPDATE follow_up SET status = 'sent' WHERE status = 'kept' AND at < unixepoch() - {LONGEST}"),
        [],
    )?;
    let failed = store.conn.execute(
        &format!(
            "UPDATE follow_up SET status = CASE WHEN status IN ('sending', '{UNSURE}') THEN 'failed: {UNSURE}'
               WHEN status = 'there' THEN 'failed: It has waited on that computer for 6 days, and can still arrive.'
               ELSE iif(computer IS NULL, 'failed: This session could not take it for 7 days.', 'failed: That computer could not be reached for 7 days.') END
             WHERE status = '{UNSURE}' -- as an older AgentMind left it, and nobody could remove it
               OR status = 'waiting' AND at < unixepoch() - {LONGEST}
               OR computer IS NOT NULL AND status IN ('sending', 'there') AND claimed_at < unixepoch() - 6 * 86400"
        ),
        [],
    )?;
    Ok(failed)
}

/// Its request, and the one it would then stand before there. None when it does not wait on the other computer.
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

/// In seconds.
pub(super) const LONGEST: i64 = 7 * 86400;
