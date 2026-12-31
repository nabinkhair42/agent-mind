//! How we know that a follow-up reached its agent, and what becomes of one of which nobody knows it.

use super::{NOT_STARTED, UNSURE, change, free, plugin_alive, set_status};
use crate::{LiveSession, Res, unsure};
use agentmind::pictures;
use agentmind::store::{Store, clean_body};
use agentmind::turns;
use rusqlite::params;
use std::path::Path;

/// Also puts right what was given up on while the agent had it.
pub(crate) fn confirm(store: &Store) -> Res<()> {
    let taken: Vec<(i64, String, String, String, i64, bool)> = store
        .conn
        .prepare_cached(
            // One that was sent again counts from its first try, which can be the one that arrived.
            "SELECT id, session, text, status, coalesce((SELECT min(claimed_at) FROM follow_up e WHERE e.session = f.session AND e.key = f.key), claimed_at), stopped IS NOT NULL
             FROM follow_up f WHERE computer IS NULL AND claimed_at IS NOT NULL
               AND (status IN ('sending', 'given') OR status LIKE 'failed%' AND claimed_at > unixepoch() - 7 * 86400
                 AND NOT EXISTS (SELECT 1 FROM follow_up g WHERE g.session = f.session AND g.key = f.key AND g.id > f.id))
             -- One on its way takes its own record before an old failure of the same words can take it.
             ORDER BY status LIKE 'failed%', claimed_at, id",
        )?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)))?
        .collect::<Result<_, _>>()?;
    for (id, session, text, status, since, stopped) in taken {
        if status.starts_with("failed") && !unsure(&status) {
            continue;
        }
        if let Some(at) = arrived(store, &session, &text, since)? {
            let sql =
                "UPDATE follow_up SET status = 'sent', arrived = ?2, stopped = NULL WHERE id = ?1 AND status = ?3";
            change(store, &session, |db| {
                let was = db.execute(sql, params![id, at, status])? > 0;
                // Those behind it stood still because this one was given up on, and it arrived after all.
                if was && stopped {
                    turns::speaks(db, &session)?;
                }
                Ok(())
            })?;
        }
    }
    Ok(())
}

/// The first message with its words after the last one that was found: no agent but OpenCode writes our id beside them.
// shortcut: a text that begins with `<` can look like one that a tool wrote, so the reader leaves it out and this never
// finds it. Read the ids that Codex and VS Code give when that happens.
fn arrived(store: &Store, session: &str, text: &str, since: i64) -> Res<Option<String>> {
    let said: Vec<(String, String)> = store
        .conn
        .prepare_cached(
            "SELECT n.body, e.at FROM edge e JOIN node n ON n.id = e.src
             WHERE e.dst = 'session:' || ?1 AND e.rel = 'said_in' AND e.at >= strftime('%Y-%m-%dT%H:%M:%S', ?2, 'unixepoch')
               AND e.at > coalesce((SELECT max(arrived) FROM follow_up WHERE session = ?1), '') AND n.label = 'user' ORDER BY e.at",
        )?
        .query_map(params![session, since], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<Result<_, _>>()?;
    if said.is_empty() {
        return Ok(None);
    }
    // An agent can change the ends of lines and trim the text.
    let words = |text: &str| pictures::split(text).1.chars().filter(|c| !c.is_whitespace()).collect::<String>();
    let wanted = words(&clean_body(text.trim()));
    Ok(said.into_iter().find(|(body, _)| words(body) == wanted).map(|(_, at)| at))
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

/// It may have arrived, and sending it again could make an agent do the work twice, so the user decides. Two minutes is
/// well past the longest a send can take, except in a Claude session whose plugin still runs: it can wait for a turn to
/// end.
pub(crate) fn fail_abandoned(store: &Store, data: Option<&Path>) -> Res<()> {
    let mut stmt = store
        .conn
        .prepare("SELECT id, session FROM follow_up WHERE status = 'sending' AND computer IS NULL AND claimed_at < unixepoch() - 120")?;
    let old: Vec<(i64, String)> = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_, _>>()?;
    for (id, session) in old {
        if !data.is_some_and(|data| plugin_alive(data, &session)) {
            set_status(store, &session, id, &format!("failed: {UNSURE}"))?;
        }
    }
    Ok(())
}
