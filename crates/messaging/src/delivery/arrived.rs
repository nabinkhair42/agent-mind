//! How we know that a follow-up reached its agent, and what becomes of one of which nobody knows it.

use super::{NOT_STARTED, UNSURE, change, free, plugin_alive, set_status};
use crate::agents::QUICK;
use crate::{Error, LiveSession, Res, unsure};
use agentmind::pictures;
use agentmind::store::{Store, clean_body};
use agentmind::turns;
use rusqlite::params;
use std::path::Path;
use std::time::{Duration, Instant};

/// Also puts right what was given up on while the agent had it.
pub(crate) fn confirm(store: &Store) -> Res<()> {
    link(store)?;
    let linked: Vec<(i64, String, String, String, bool)> = store
        .conn
        .prepare_cached(
            "SELECT f.id, f.session, f.status, e.at, f.stopped IS NOT NULL
             FROM follow_up f JOIN node n ON n.rowid = f.node JOIN edge e ON e.src = n.id AND e.dst = 'session:' || f.session AND e.rel = 'said_in'
             WHERE f.computer IS NULL AND (f.status IN ('sending', 'given') OR f.status LIKE 'failed%')",
        )?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))?
        .collect::<Result<_, _>>()?;
    for (id, session, status, at, stopped) in linked {
        let sql = "UPDATE follow_up SET status = 'sent', arrived = ?2, stopped = NULL WHERE id = ?1 AND status = ?3";
        change(store, &session, |db| {
            let was = db.execute(sql, params![id, at, status])? > 0;
            // Those behind it stood still because this one was given up on, and it arrived after all.
            if was && stopped {
                turns::speaks(db, &session)?;
            }
            Ok(())
        })?;
    }
    Ok(())
}

/// In seconds, how long after its claim a follow-up that its agent has is looked for in the record. Then its words go.
const LINKS: i64 = 600;

/// Which message of the record each follow-up here became, the one place that compares words: no agent but OpenCode
/// writes our id beside them. The window knows a message by this from Enter to the record, and `confirm` that it arrived
/// (issue 110). A command gets none, as the agent writes no such message.
pub fn link(store: &Store) -> Res<()> {
    let open: Vec<(i64, String, String, String, i64)> = store
        .conn
        .prepare_cached(
            // One that was sent again counts from its first try, which can be the one that arrived.
            "SELECT id, session, text, status, coalesce((SELECT min(claimed_at) FROM follow_up e WHERE e.session = f.session AND e.key = f.key), claimed_at)
             FROM follow_up f WHERE computer IS NULL AND claimed_at IS NOT NULL AND node IS NULL AND text <> '' AND ltrim(text) NOT LIKE '/%'
               AND (status IN ('sending', 'given') OR status = 'sent' AND claimed_at > unixepoch() - ?1
                 OR status LIKE 'failed%' AND claimed_at > unixepoch() - 7 * 86400
                   AND NOT EXISTS (SELECT 1 FROM follow_up g WHERE g.session = f.session AND g.key = f.key AND g.id > f.id))
             -- One on its way takes its own record before an old failure of the same words can take it.
             ORDER BY status LIKE 'failed%', claimed_at, id",
        )?
        .query_map([LINKS], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))?
        .collect::<Result<_, _>>()?;
    for (id, session, text, status, since) in open {
        if status.starts_with("failed") && !unsure(&status) {
            continue;
        }
        if let Some(node) = found(store, &session, &text, since)? {
            store.conn.execute("UPDATE follow_up SET node = ?2 WHERE id = ?1 AND node IS NULL", params![id, node])?;
        }
    }
    // Never found, as when the agent changed the words: the trigger `follow_up_done` did not take them.
    store.conn.execute(
        "UPDATE follow_up SET text = '' WHERE id IN (
           WITH RECURSIVE tries(id) AS (
             SELECT id FROM follow_up WHERE status = 'sent' AND node IS NULL AND text <> '' AND coalesce(claimed_at, 0) <= unixepoch() - ?1
             UNION SELECT f.again FROM follow_up f JOIN tries USING (id) WHERE f.again IS NOT NULL)
           SELECT id FROM tries)",
        [LINKS],
    )?;
    Ok(())
}

/// The first message with its words from `since` on that no other follow-up became.
// shortcut: a text that begins with `<` can look like one that a tool wrote, so the reader leaves it out and this never
// finds it. Read the ids that Codex and VS Code give when that happens.
fn found(store: &Store, session: &str, text: &str, since: i64) -> Res<Option<i64>> {
    let said: Vec<(String, i64)> = store
        .conn
        .prepare_cached(
            "SELECT n.body, n.rowid FROM edge e JOIN node n ON n.id = e.src
             WHERE e.dst = 'session:' || ?1 AND e.rel = 'said_in' AND e.at >= strftime('%Y-%m-%dT%H:%M:%S', ?2, 'unixepoch')
               AND n.label = 'user' AND n.rowid NOT IN (SELECT node FROM follow_up WHERE session = ?1 AND node IS NOT NULL)
             ORDER BY e.at, n.rowid",
        )?
        .query_map(params![session, since], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<Result<_, _>>()?;
    if said.is_empty() {
        return Ok(None);
    }
    // An agent can change the ends of lines and trim the text.
    let words = |text: &str| pictures::split(text).1.chars().filter(|c| !c.is_whitespace()).collect::<String>();
    let wanted = words(&clean_body(text.trim()));
    Ok(said.into_iter().find(|(body, _)| words(body) == wanted).map(|(_, node)| node))
}

/// How long an agent that is free may take to start on a follow-up. Codex looks every 10 seconds for new ones.
const LATE: i64 = 120;

pub(crate) fn late(store: &Store) -> Res<Vec<(i64, String)>> {
    let sql = format!(
        "SELECT f.id, f.session FROM follow_up f LEFT JOIN node n ON n.id = 'session:' || f.session
         WHERE f.status = 'given' AND max(f.claimed_at, coalesce(unixepoch(n.at), 0)) < unixepoch() - {LATE}"
    );
    Ok(store.conn.prepare_cached(&sql)?.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_, _>>()?)
}

/// They never go again by themselves.
pub(crate) fn give_up(store: &Store, live: &[LiveSession], late: &[(i64, String)]) -> Res<()> {
    for (id, session) in late {
        let open = live.iter().find(|s| s.session == *session);
        if open.map_or(Ok(true), |s| free(store, s))? {
            set_status(store, session, *id, &format!("failed: {NOT_STARTED}"))?;
        }
    }
    Ok(())
}

/// In seconds: a row still being sent after so long counts as lost, see `fail_abandoned`.
const ABANDONED: i64 = 120;

/// Before the last step of a send that began at `since`: later than this nothing goes, so that no follow-up arrives after
/// `fail_abandoned` said that it may have (S2 of review 103). That step may take `QUICK` itself. Nothing was sent then,
/// so it waits, and the program that is open by then takes it at once the next time.
pub(crate) fn in_time(since: Instant) -> Res<()> {
    let latest = Duration::from_secs(ABANDONED.unsigned_abs()).saturating_sub(QUICK * 2);
    if since.elapsed() < latest { Ok(()) } else { Err(Error::Later) }
}

/// It may have arrived, and sending it again could make an agent do the work twice, so the user decides. Two minutes is
/// well past the longest a send can take, except in a Claude session whose plugin still runs: it can wait for a turn to
/// end.
pub(crate) fn fail_abandoned(store: &Store, data: Option<&Path>) -> Res<()> {
    let mut stmt = store
        .conn
        .prepare("SELECT id, session FROM follow_up WHERE status = 'sending' AND computer IS NULL AND claimed_at < unixepoch() - ?1")?;
    let old: Vec<(i64, String)> =
        stmt.query_map([ABANDONED], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_, _>>()?;
    for (id, session) in old {
        if !data.is_some_and(|data| plugin_alive(data, &session)) {
            set_status(store, &session, id, &format!("failed: {UNSURE}"))?;
        }
    }
    Ok(())
}
