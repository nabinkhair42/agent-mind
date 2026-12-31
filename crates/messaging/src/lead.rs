//! What the control room of a person may do with their other sessions (ADR 0038). It is checked on the device with the
//! session that gets it, at the moment when it goes: the person can have taken the role back meanwhile.

use crate::delivery::{Claimed, change};
use crate::exchange::says;
use crate::free::known_free;
use crate::modes::NOT_YOURS;
use crate::queue::THEIRS;
use crate::runs::{Caller, is_known, may_lead};
use crate::started::surely_began;
use crate::{Res, SCHEMA, ask};
use agentmind::live::now;
use agentmind::models::Choice;
use agentmind::modes::{known, offered, unchecked};
use agentmind::steps::transcript;
use agentmind::store::{Act, Lead, Store, TELL, clip};
use rusqlite::OptionalExtension;
use std::time::Duration;

pub const NO_ROLE: &str = "Only a control room can do that, and your session is none for that one. Only your person can make it one, with \
\"Make this the control room\" in the menu of your session in AgentMind. Ask them when you need it. Nothing was changed.";
pub const NOT_FREED: &str =
    "The control room may not turn on a mode without checks. Its person can allow that when they give it the role.";
const NOT_ITS_OWN: &str = "Only the session that began it can put it away, or a control room for it, and yours is neither. Nothing was put away.";
/// Behind a refusal of `free::KEPT`.
pub(crate) const HOW: &str = "Your person can name it with @ in a message to you, or make your session their control room in its \
menu in AgentMind, and then this works.";
const STOP: &str = "led_stop:";

/// The role with which the session `by` leads the one with the agent's own id `to`, and whether its words go to that one
/// also when it works without checks. `led`: the command that wrote them showed that it comes from the control room, see
/// `runs`. A session without checks hears all answers in the exchanges that it began, and what AgentMind says of them: it
/// asked for them (ADR 0050). Only AgentMind writes a mark, and one of an answer only on a message to the one that began.
pub(crate) fn role(store: &Store, by: &str, to: &str, mark: &str, led: bool) -> Res<(Option<Lead>, bool)> {
    let answers = mark.starts_with("answers ") || mark.starts_with("end of ");
    let hears = answers && (by.starts_with(TELL) || store.is_own(by)?);
    let lead = if led { store.lead_of(by, &format!("session:{to}"))? } else { None };
    Ok((lead.clone(), lead.is_some() || hears))
}

/// Whether the person picked the session `node` with @ in their newest message that reached the caller, which shows that it
/// is the program of that session (ADR 0052). Looked at once, when the caller writes: what it wrote then goes also later.
/// One that still waits gives nothing and ends nothing.
pub(crate) fn named(store: &Store, caller: &Caller, node: &str) -> Res<bool> {
    let Some(me) = caller.session.filter(|_| is_known(store, caller)) else { return Ok(false) };
    store.conn.execute_batch(SCHEMA)?;
    let sql = format!(
        "SELECT coalesce(names, '') FROM follow_up WHERE session = ?1 AND told IS NULL AND NOT {THEIRS}
           AND status IN ('given', 'sent') ORDER BY claimed_at DESC, id DESC LIMIT 1"
    );
    let names: Option<String> = store.conn.query_row(&sql, [me], |r| r.get(0)).optional()?;
    let bare = node.trim_start_matches("session:");
    Ok(names.is_some_and(|names| names.lines().any(|name| name == bare)))
}

/// Whether a message may bring its model and its mode.
pub(crate) fn may_choose(store: &Store, session: &str, followup: &Claimed) -> Res<()> {
    let mode = followup.choice.mode.as_deref();
    match &followup.lead {
        _ if followup.by_person() || followup.choice == Choice::default() => Ok(()),
        // One that is not connected any more keeps its model.
        None if mode.is_none() && followup.sender.is_some() => Ok(()),
        None => Err(NOT_YOURS.into()),
        Some(lead) if mode.is_some_and(unchecked) && !lead.frees && !known_free(store, session)? => {
            Err(NOT_FREED.into())
        }
        Some(_) => Ok(()),
    }
}

/// Work of a control room arrives also where its mode or its model cannot be had. It hears why.
pub(crate) fn without_choice(store: &Store, session: &str, followup: &Claimed, why: &str) -> Res<()> {
    let thread: Option<String> = change(store, session, |db| {
        let sql = "UPDATE follow_up SET status = 'waiting', choice = NULL WHERE id = ?1 AND status = 'sending' RETURNING thread";
        db.query_row(sql, [followup.id], |r| r.get(0)).optional()
    })?
    .flatten();
    let words =
        format!("This session could not take the mode or the model that you chose. {why} It gets the work as it is.");
    thread.map_or(Ok(()), |thread| says(store, session, &thread, &words))
}

/// Notes in the conversation of the session that the control room gave it another mode. `at` is in seconds since 1970.
pub(crate) fn note_choice(store: &Store, session: &str, followup: &Claimed, at: i64) -> Res<()> {
    let Some(mode) = followup.choice.mode.as_deref().filter(|_| followup.lead.is_some()) else { return Ok(()) };
    note_mode(store, session, &followup.by, mode, at)
}

/// `by` is the control room as the graph here knows it, with `session:`.
pub fn note_mode(store: &Store, session: &str, by: &str, mode: &str, at: i64) -> Res<()> {
    let agent = crate::source(store, session)?.map(|(path, _)| crate::Agent::of_source(&path));
    let name = agent.and_then(|agent| known(agent, mode)).map_or(mode.into(), |mode| mode.name);
    let title = store.about(by)?.map_or("the control room".into(), |(_, title, _)| clip(&title, 80));
    Ok(store.note_mode(session, &format!("{name}, by {title}"), at)?)
}

/// Before the control room stops a turn. Its own stop does not hold back the work that it gives after that.
pub fn note_stop(store: &Store, session: &str) -> Res<()> {
    store.set_meta(&format!("{STOP}{session}"), &now().to_string())?;
    Ok(())
}

/// Lets the sessions go on that a control room stopped, once it gave them something else to do. A stop of the person stays.
pub(crate) fn go_on(store: &Store) -> Res<()> {
    let sql = "SELECT f.session, f.told FROM meta m JOIN follow_up f ON m.key = ?1 || f.session JOIN turn t ON t.session = f.session
               WHERE m.key LIKE ?1 || '%' AND f.status = 'waiting' AND f.told LIKE 'session:%' AND f.computer IS NULL AND f.led = 1
                 AND t.why = 'stopped' AND abs(unixepoch(t.paused) - CAST(m.value AS INTEGER)) < 30 AND coalesce(t.go_on, 0) <= unixepoch(t.paused)";
    let waits: Vec<(String, String)> =
        store.conn.prepare_cached(sql)?.query_map([STOP], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_, _>>()?;
    for (session, by) in waits {
        if store.lead_of(&by, &format!("session:{session}"))?.is_some() {
            crate::go_on(store, &session)?;
        }
    }
    store.conn.execute(
        "DELETE FROM meta WHERE key LIKE ?1 || '%' AND CAST(value AS INTEGER) < unixepoch() - 86400",
        [STOP],
    )?;
    Ok(())
}

/// The mode with this id or name, for the agent of the session. One that nobody knows here is asked of the agent.
pub fn mode_id(store: &Store, node: &str, wanted: &str) -> Res<String> {
    let agent = match transcript(&store.conn, node)?.0 {
        Some(path) => Some(crate::Agent::of_source(&path)),
        None => store.agent_of(node)?,
    };
    let all = agent.map(offered).unwrap_or_default();
    let fits = |mode: &&agentmind::modes::Mode| mode.id == wanted || mode.name.eq_ignore_ascii_case(wanted.trim());
    Ok(all.iter().find(fits).map_or(wanted.trim(), |mode| &mode.id).into())
}

/// Asks the engine to do something with a session, here or on another device of the person. The caller is the control room.
/// Returns what came of it.
pub fn direct(store: &Store, caller: &Caller, to: &str, act: &Act, limit: Duration) -> Res<String> {
    let me = caller.session.ok_or(NO_ROLE)?;
    store.conn.execute_batch(SCHEMA)?;
    let node = store.meant(to, me)??;
    if store.lead_of(&format!("session:{me}"), &node)?.is_none() {
        return Err(NO_ROLE.into());
    }
    may_lead(store, caller, &node)?;
    let (computer, there) = match store.owner(&node)? {
        Some((computer, _, there)) => (computer, there),
        None => (String::new(), node.trim_start_matches("session:").into()),
    };
    Ok(ask::act_there(store, &computer, &there, &(me.into(), act.clone()), limit)?)
}

/// Asks the window here to archive a session, which can be on another device of the person. Returns what came of it.
pub fn archive(store: &Store, caller: &Caller, to: &str, limit: Duration) -> Res<String> {
    let (me, node) = may_archive(store, caller, to)?;
    Ok(ask::act_there(store, "", &node, &(me, Act::Archive), limit)?)
}

/// The caller, by the agent's own id, and the session as the graph here knows it.
fn may_archive(store: &Store, caller: &Caller, to: &str) -> Res<(String, String)> {
    let me = caller.session.ok_or(NOT_ITS_OWN)?;
    store.conn.execute_batch(SCHEMA)?;
    let (by, node) = (format!("session:{me}"), store.meant(to, me)??);
    if !store.is_own(&node)? || !surely_began(store, &by, &node)? {
        if store.lead_of(&by, &node)?.is_none() {
            return Err(NOT_ITS_OWN.into());
        }
        may_lead(store, caller, &node)?;
    }
    Ok((me.into(), node))
}

#[cfg(test)]
mod tests;
