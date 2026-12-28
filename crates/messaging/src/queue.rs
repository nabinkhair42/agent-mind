//! The follow-ups of a person and what can be done with them while they wait.

use super::delivery::{change, confirm, fail_abandoned, goes, joins, signal, source, waiting};
use super::outgoing::fail_old;
use super::{
    Agent, Command, Given, Homes, MAX_BYTES, Queued, Res, SCHEMA, agents, codex, data_folder, is_id, log, modes,
    opencode, tell, vscode,
};
use crate::outgoing::LONGEST;
use agentmind::models::Choice;
use agentmind::store::{Store, TELL};
use agentmind::team::{self, NOT_TYPED, Peer};
use agentmind::turns::Why;
use agentmind::usage;
use agentmind::{models, turns};
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use std::path::Path;

pub fn enqueue(store: &Store, session: &str, text: &str) -> Res<i64> {
    enqueue_with(store, session, text, &Choice::default())
}

/// The same, and from this one on the session works with the `choice`. It fails when the session cannot take that.
pub fn enqueue_with(store: &Store, session: &str, text: &str, choice: &Choice) -> Res<i64> {
    check(text)?;
    insert(store, session, text, None, None, choice)
}

/// Whether the `sender` of a follow-up is another computer that this person did not call their own. For SQL.
pub(super) const THEIRS: &str =
    "(sender IS NOT NULL AND NOT EXISTS (SELECT 1 FROM meta WHERE key = 'mine:' || sender))";

/// Saves a follow-up from another computer in the team. The agent is told who sent it, and it does not count as the words
/// of this computer's user, unless that computer is theirs too. It fails if that computer is removed before it is delivered.
pub fn enqueue_from(store: &Store, session: &str, sender: &Peer, text: &str, choice: &Choice) -> Res<i64> {
    may_choose(store, sender, choice)?;
    let (text, told) = named(store, "Follow-up", sender, text)?;
    if told && choice.mode.is_some() {
        return Err(modes::NOT_YOURS.into());
    }
    insert(store, session, &text, Some(&sender.id), told.then_some(""), choice)
}

/// Refuses a mode that a teammate chose. From another computer of the same person it is as good as chosen here.
pub(super) fn may_choose(store: &Store, sender: &Peer, choice: &Choice) -> Res<()> {
    if choice.mode.is_none() || store.is_mine(&sender.id)? { Ok(()) } else { Err(modes::NOT_YOURS.into()) }
}

/// The words of another computer as the agent gets them, and whether an agent there wrote them. That one signed them
/// itself (`tell`), so they are never taken for the person's, also on a computer of the same person.
pub(super) fn named(store: &Store, what: &str, sender: &Peer, text: &str) -> Res<(String, bool)> {
    if !store.is_mine(&sender.id)? {
        return Ok((signed(what, &sender.name, text)?, false));
    }
    check(text)?;
    Ok((text.into(), text.starts_with(NOT_TYPED)))
}

/// Queues a failed follow-up again as it was written, and still from whoever sent it.
pub fn send_again(store: &Store, session: &str, id: i64) -> Res<i64> {
    store.conn.execute_batch(SCHEMA)?;
    let saved = change(store, session, |db| {
        let sql = "INSERT INTO follow_up(session, text, sender, key, computer, choice, told, request, at, again)
                   SELECT session, text, sender, key, computer, choice, told, iif(computer IS NULL, NULL, lower(hex(randomblob(32)))), unixepoch(), id FROM follow_up f
                   WHERE id = ?1 AND session = ?2 AND status LIKE 'failed%' AND text <> ''
                     AND NOT EXISTS (SELECT 1 FROM computer c WHERE c.id IN (f.sender, f.computer) AND c.removed) RETURNING id";
        let id = db.query_row(sql, params![id, session], |r| r.get(0)).optional()?;
        turns::speaks(db, session)?;
        Ok(id)
    })?;
    saved.ok_or_else(|| {
        "This cannot be sent again: it did not fail, or the computer that sent it or takes it left the team.".into()
    })
}

/// Saves a command that this computer's user typed for a session here, such as `/compact`. For Claude Code only one that
/// `commands` names: it can read any other as plain text. For the others `deliver` looks.
pub fn enqueue_command(store: &Store, session: &str, text: &str, choice: &Choice) -> Res<i64> {
    check_command(text)?;
    insert(store, session, text.trim(), None, None, choice)
}

/// The commands that an open session on this computer runs when a follow-up begins with one, as its agent names them
/// itself. Empty for an agent that reads them as text, or that cannot be asked now. Can take ten seconds.
pub fn commands(homes: &Homes, agent: Agent, session: &str) -> Vec<Command> {
    match agent {
        _ if crate::line::has(session) => crate::line::ours(session).map(|line| line.commands()).unwrap_or_default(),
        Agent::Claude => agents::claude_commands(&homes.data, session),
        Agent::OpenCode => opencode::commands(&homes.opencode, session).unwrap_or_default(),
        Agent::Copilot => vscode::commands(&homes.vscode, session),
        Agent::Codex => codex::commands(&codex::home_of(homes, session), session),
        Agent::Antigravity | Agent::Kiro | Agent::Cursor | Agent::Grok | Agent::Cline => Vec::new(),
    }
}

/// The same for a finished session, which goes on in a program of AgentMind. The other agents list none without a session.
pub fn finished_commands(store: &Store, homes: &Homes, session: &str) -> Res<Vec<Command>> {
    let Some((path, folder)) = source(store, session)? else { return Ok(Vec::new()) };
    match Agent::of_source(&path) {
        Agent::Claude => agents::last_commands(store, &homes.data, Path::new(&folder)),
        Agent::Codex => Ok(commands(homes, Agent::Codex, session)),
        _ => Ok(Vec::new()),
    }
}

/// Refuses a command that the agent does not list. Some that it knows are not in the list, because they change what the
/// agent may do. `listed` can take ten seconds and is asked only for a command.
pub(super) fn offered(text: &str, listed: impl FnOnce() -> Vec<Command>) -> Res<()> {
    match command(text) {
        Some((name, _)) if !listed().iter().any(|command| command.name == name) => {
            Err(format!("The agent does not offer /{name} here now, so nothing was sent.").into())
        }
        _ => Ok(()),
    }
}

pub fn command(text: &str) -> Option<(&str, &str)> {
    let (name, rest) =
        text.trim().strip_prefix('/').map(|text| text.split_once(char::is_whitespace).unwrap_or((text, "")))?;
    (!name.is_empty()).then(|| (name, rest.trim_start()))
}

/// Gives a follow-up that waits another place: before another one of its session, or at the end. It changes places only
/// with others that wait as well, so nothing goes before one that is being sent.
pub fn move_to(store: &Store, session: &str, id: i64, before: Option<i64>) -> Res<()> {
    arrange(store, session, id, before, None)
}

/// The same for one that a teammate sent here. It changes places only with others from there, so nobody else waits longer.
pub fn move_from(store: &Store, id: i64, before: Option<i64>, sender: &str) -> Res<()> {
    store.conn.execute_batch(SCHEMA)?;
    let sql = "SELECT session FROM follow_up WHERE id = ?1 AND sender = ?2";
    let session: Option<String> = store.conn.query_row(sql, params![id, sender], |r| r.get(0)).optional()?;
    arrange(store, &session.ok_or(GONE)?, id, before, Some(sender))
}

pub(super) const GONE: &str = "It cannot be moved: it is being sent, was sent already or was removed.";

fn arrange(store: &Store, session: &str, id: i64, before: Option<i64>, sender: Option<&str>) -> Res<()> {
    store.conn.execute_batch(SCHEMA)?;
    let moved = change(store, session, |db| {
        let Some((order, places)) = order(db, session, id, before, sender)? else { return Ok(false) };
        for (id, place) in order.iter().zip(places) {
            db.execute("UPDATE follow_up SET place = ?2 WHERE id = ?1", [*id, place])?;
        }
        Ok(true)
    })?;
    if moved { Ok(()) } else { Err(GONE.into()) }
}

/// The follow-ups that wait where this one waits, in their new order, and the places they share. None when it no longer
/// waits, or `before` was removed. `before` can be any follow-up of the session, also one that was taken a moment ago.
pub(super) fn order(
    db: &Connection,
    session: &str,
    id: i64,
    before: Option<i64>,
    sender: Option<&str>,
) -> rusqlite::Result<Option<(Vec<i64>, Vec<i64>)>> {
    let mut stmt = db.prepare_cached(
        "SELECT id, coalesce(place, id) FROM follow_up WHERE session = ?1 AND status IN ('waiting', 'there')
           AND status = (SELECT status FROM follow_up WHERE id = ?2) AND (?3 IS NULL OR sender = ?3) ORDER BY 2",
    )?;
    let rows = stmt.query_map(params![session, id, sender], |r| Ok((r.get(0)?, r.get(1)?)))?;
    let (mut order, places): (Vec<i64>, Vec<i64>) = rows.collect::<Result<Vec<(i64, i64)>, _>>()?.into_iter().unzip();
    let Some(from) = order.iter().position(|other| *other == id) else { return Ok(None) };
    let mut end = i64::MAX;
    if let Some(before) = before {
        let sql = "SELECT coalesce(place, id) FROM follow_up WHERE id = ?1 AND session = ?2";
        let Some(place) = db.query_row(sql, params![before, session], |r| r.get(0)).optional()? else {
            return Ok(None);
        };
        end = place;
    }
    let to = places.iter().enumerate().filter(|(ix, place)| *ix != from && **place < end).count();
    order.remove(from);
    order.insert(to, id);
    Ok(Some((order, places)))
}

/// Gives a waiting follow-up new words, and it keeps its place. `was` is the text the person saw: when that is not
/// what is stored, as with a hidden secret, nothing changes. The words of a teammate or another agent are theirs alone.
/// `command` says that the new words are one that `commands` names.
pub fn reword(store: &Store, session: &str, id: i64, was: &str, text: &str, command: bool) -> Res<()> {
    if command {
        check_command(text)?
    } else {
        check(text)?
    }
    let text = if command { text.trim() } else { text };
    store.conn.execute_batch(SCHEMA)?;
    let changed = change(store, session, |db| {
        // With its old key, OpenCode would answer new words with the old message.
        let sql = "UPDATE follow_up SET text = ?4, key = iif(text = ?4, key, NULL)
                   WHERE id = ?1 AND session = ?2 AND text = ?3 AND status = 'waiting' AND sender IS NULL AND told IS NULL RETURNING again";
        let changed = db.query_row(sql, params![id, session, was, text], |r| r.get::<_, Option<i64>>(0)).optional()?;
        db.execute(EARLIER_TRIES, [changed.flatten()])?;
        Ok(changed)
    })?;
    if changed.is_none() { Err(TOO_LATE.into()) } else { Ok(()) }
}

/// Holds a follow-up that waits here, and those behind it, while somebody edits it. It ends by itself 30 seconds after the
/// last call: whoever edited it can be gone, and the mod in a Claude Code session takes follow-ups in a program of its own.
pub fn hold(store: &Store, session: &str, id: i64, held: bool) -> Res<()> {
    store.conn.execute_batch(SCHEMA)?;
    let sql = "UPDATE follow_up SET held = iif(?3, unixepoch() + 30, NULL) WHERE id = ?1 AND session = ?2 AND status = 'waiting'";
    let changed = change(store, session, |db| db.execute(sql, params![id, session, held]))?;
    if changed == 0 && held { Err(TOO_LATE.into()) } else { Ok(()) }
}

const TOO_LATE: &str = "It is being sent or was sent already.";

/// Marks a follow-up that waits here to go into the running turn, before the others. When the turn has ended by the time
/// it is delivered, it goes as a normal one. One that has left already is fine too: it never goes twice.
pub fn send_now(store: &Store, session: &str, id: i64) -> Res<()> {
    store.conn.execute_batch(SCHEMA)?;
    let sql = "SELECT text, status, sender IS NULL AND told IS NULL AND computer IS NULL, choice IS NOT NULL FROM follow_up WHERE id = ?1 AND session = ?2";
    let row = store
        .conn
        .query_row(sql, params![id, session], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
        .optional()?;
    let (text, status, mine, chosen): (String, String, bool, bool) = row.ok_or("It was removed.")?;
    if !mine {
        return Err("Only what you wrote for a session on this computer can be sent now.".into());
    }
    if status.starts_with("failed") {
        return Err("It was not delivered. Send it again first.".into());
    }
    if command(&text).is_some() {
        return Err("A command is a turn of its own, so it cannot go into the running one.".into());
    }
    if chosen && status == "waiting" {
        return Err("The running turn keeps its model and its mode.".into());
    }
    change(store, session, |db| {
        db.execute("UPDATE follow_up SET now = 1, held = NULL WHERE id = ?1 AND status = 'waiting'", [id])
    })?;
    Ok(())
}

/// Removes a follow-up that waits or failed, whoever wrote it.
pub fn remove(store: &Store, session: &str, id: i64) -> Res<()> {
    store.conn.execute_batch(SCHEMA)?;
    let removed = change(store, session, |db| {
        let sql = "DELETE FROM follow_up WHERE id = ?1 AND session = ?2 AND (status = 'waiting' OR status LIKE 'failed%') RETURNING again";
        let removed = db.query_row(sql, params![id, session], |r| r.get::<_, Option<i64>>(0)).optional()?;
        db.execute(EARLIER_TRIES, [removed.flatten()])?;
        Ok(removed.is_some())
    })?;
    if removed { Ok(()) } else { Err(TOO_LATE.into()) }
}

/// Takes everything of a session out of the queue, for one that the person deletes. Returns the texts.
pub fn forget(store: &Store, session: &str) -> Res<Vec<String>> {
    store.conn.execute_batch(SCHEMA)?;
    store.conn.execute("DELETE FROM event WHERE session = ?1", [session])?;
    let mut stmt =
        store.conn.prepare("DELETE FROM follow_up WHERE session = ?1 AND computer IS NULL RETURNING text")?;
    Ok(stmt.query_map([session], |r| r.get(0))?.collect::<Result<_, _>>()?)
}

/// `send_again` leaves the failed row behind the new one, so it has to go with it. `?1` is the one that was sent again.
const EARLIER_TRIES: &str = "WITH RECURSIVE tries(id) AS (SELECT ?1 UNION SELECT f.again FROM follow_up f JOIN tries USING (id) WHERE f.again IS NOT NULL)
  DELETE FROM follow_up WHERE id IN tries AND status LIKE 'failed%'";

pub(super) fn signed(what: &str, name: &str, text: &str) -> Res<String> {
    let signed = team::signed(what, name, text).ok_or("This does not say who sent it.")?;
    check(text)?;
    Ok(signed)
}

pub(super) fn insert(
    store: &Store,
    session: &str,
    text: &str,
    sender: Option<&str>,
    told: Option<&str>,
    choice: &Choice,
) -> Res<i64> {
    check_session(session)?;
    // It would wait for nothing.
    if source(store, session)?.is_some_and(|(path, _)| Agent::of_source(&path) == Agent::Cline) {
        return Err(crate::cline::ELSEWHERE.into());
    }
    let choice = kept(choice)?;
    store.conn.execute_batch(SCHEMA)?;
    let by_person = told.is_none() && sender.map_or(Ok(true), |id| store.is_mine(id))?;
    let saved = change(store, session, |db| {
        // Checked in the same step, because the sender can be removed at this very moment.
        let sql =
            "INSERT INTO follow_up(session, text, sender, choice, told, at) SELECT ?1, ?2, ?3, ?4, ?5, unixepoch()
                   WHERE ?3 IS NULL OR EXISTS (SELECT 1 FROM computer WHERE id = ?3 AND NOT removed) RETURNING id";
        if by_person {
            turns::speaks(db, session)?;
        }
        let text = if told.is_some() && sender.is_none() { numbered(db, text)? } else { text.into() };
        db.query_row(sql, params![session, text, sender, choice, told], |r| r.get(0)).optional()
    })?;
    saved.ok_or_else(|| "The computer that sent this is not in the team.".into())
}

/// Where the number of a piece of work goes that `tell` gives, and what the name above its words ends with.
pub(super) const NUMBER: &str = "tell:?";

pub(super) fn numbered(db: &Connection, text: &str) -> rusqlite::Result<String> {
    let next: i64 =
        db.query_row("SELECT coalesce((SELECT seq FROM sqlite_sequence WHERE name = 'follow_up'), 0) + 1", [], |r| {
            r.get(0)
        })?;
    // No name has such a quotation mark in it, see `signed`.
    Ok(text.replacen(&format!("{NUMBER}\""), &format!("{TELL}{next}\""), 1))
}

/// A choice as the table keeps it. It can come from another computer, and ends on a command line.
pub(super) fn kept(choice: &Choice) -> Res<Option<String>> {
    choice.check()?;
    let lines = [&choice.model, &choice.effort, &choice.mode].map(|id| id.as_deref().unwrap_or_default()).join("\n");
    Ok(Some(lines.trim_end().into()).filter(|lines: &String| !lines.is_empty()))
}

pub(super) fn chosen(kept: Option<String>) -> Choice {
    let mode = |kept: &str| kept.split('\n').nth(2).filter(|id| models::is_id(id)).map(String::from);
    kept.map(|kept| Choice { mode: mode(&kept), ..Choice::from_body(&kept) }).unwrap_or_default()
}

/// The id becomes part of a file name and can come from another device.
pub(super) fn check_session(session: &str) -> Res<()> {
    if is_id(session) { Ok(()) } else { Err("That session does not exist.".into()) }
}

/// Every follow-up for one session, in the order in which they go.
pub fn queued(store: &Store, session: &str) -> Res<Vec<Queued>> {
    select(store, "WHERE session = ?1 ORDER BY coalesce(place, id)", [session])
}

/// Every follow-up of every session, within a session in the order in which they go. Of those that were sent only the ones
/// that say which failure is over.
pub fn all_queued(store: &Store) -> Res<Vec<Queued>> {
    select(store, "WHERE status <> 'sent' OR again IS NOT NULL ORDER BY session, coalesce(place, id)", [])
}

fn select(store: &Store, rest: &str, params: impl rusqlite::Params) -> Res<Vec<Queued>> {
    store.conn.execute_batch(SCHEMA)?;
    let mut stmt = store.conn.prepare_cached(&format!(
        "SELECT id, session, text, status, sender IS NOT NULL OR told IS NOT NULL, computer, at,
           iif(status = 'waiting', strftime('%Y-%m-%d %H:%M', at + {LONGEST}, 'unixepoch', 'localtime'), NULL), again, now
         FROM follow_up {rest}"
    ))?;
    let rows = stmt.query_map(params, |r| {
        let status: String = r.get(3)?;
        let now = r.get::<_, Option<bool>>(9)? == Some(true);
        // An agent takes one for its running turn at once, but can say so only when it has read it.
        let given = match status.as_str() {
            "given" | "sending" if now => Some(Given::Now),
            "given" => Some(Given::NotStarted),
            // Its computer said that it went into the running turn.
            "there" if now => Some(Given::Now),
            _ => None,
        };
        let there = status == "there";
        let sending = status == "sending" || given.is_some();
        let status = if sending || there { "waiting".into() } else { status };
        Ok(Queued {
            id: r.get(0)?,
            session: r.get(1)?,
            text: r.get(2)?,
            status,
            sending,
            given,
            theirs: r.get(4)?,
            computer: r.get(5)?,
            there,
            at: r.get(6)?,
            until: r.get(7)?,
            again: r.get(8)?,
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Brings the queue up to date with what is known without asking an agent. Safe to call from several processes.
pub fn tend(store: &Store) -> Res<()> {
    store.conn.execute_batch(SCHEMA)?;
    let tx = Transaction::new_unchecked(&store.conn, TransactionBehavior::Immediate)?;
    if tx.execute("INSERT OR IGNORE INTO meta VALUES ('sent_emptied', '1')", [])? > 0 {
        // Those from before their words were taken out: this makes the trigger do it.
        tx.execute("UPDATE follow_up SET status = status WHERE status = 'sent'", [])?;
    }
    tx.commit()?;
    let sessions = waiting(store)?;
    confirm(store)?;
    fail_abandoned(store, data_folder(store))?;
    fail_old(store)?;
    store.note_ends()?;
    tell::report(store)?;
    log::tend(store)?;
    // The reader can have found that a session stopped or answered, and time ends a hold and some pauses.
    if let Some(folder) = data_folder(store) {
        for session in sessions {
            // The mod looks at a turn that runs only when the file is new, and can have missed it: while Claude Code asked
            // something, or before the person called that computer theirs.
            let missed = joins(&store.conn, &session)?;
            if missed || goes(&store.conn, &session)? != signal(folder, &session, "waiting").exists() {
                change(store, &session, |_| Ok(()))?;
            }
        }
    }
    Ok(())
}

/// The person lets the queue of a session go on that waits after a stop, an error or used-up credit.
pub fn go_on(store: &Store, session: &str) -> Res<()> {
    store.conn.execute_batch(SCHEMA)?;
    change(store, session, |db| turns::go_on(db, session))
}

/// The mod in a Claude Code session says how a turn ended there, in Claude Code's own word for it.
pub fn claude_ended(store: &Store, session: &str, reason: &str) -> Res<()> {
    let why = match reason {
        "aborted" => Why::Stopped,
        "error" | "refusal" => Why::Error,
        _ => return Ok(()), // Its transcript shows the answer.
    };
    check_session(session)?;
    store.conn.execute_batch(SCHEMA)?;
    change(store, session, |db| turns::stops(db, session, why))
}

/// The mod says how many tokens the context window of a session holds.
pub fn claude_window(store: &Store, session: &str, size: i64) -> Res<()> {
    check_session(session)?;
    Ok(usage::sized(&store.conn, &format!("session:{session}"), size)?)
}

pub(super) fn check(text: &str) -> Res<()> {
    // The agents trim the text first, some of them also a byte order mark.
    let start = text.trim_start_matches(|c: char| c.is_whitespace() || c.is_control() || c == '\u{feff}');
    if start.is_empty() {
        return Err("Write something first.".into());
    }
    if start.starts_with(['/', '!']) {
        return Err(
            "This cannot start with / or !, because an agent can read that as a command. Put a word before it.".into(),
        );
    }
    // No program can be started with one in its arguments, and a failed follow-up would pause those behind it.
    if text.contains('\0') {
        return Err("This contains a character that no agent can take. Type it again instead of pasting it.".into());
    }
    if text.len() > MAX_BYTES {
        return Err("This is too long. Keep it under 30,000 characters.".into());
    }
    Ok(())
}

pub(super) fn check_command(text: &str) -> Res<()> {
    let (name, rest) = command(text).ok_or("This is not a command.")?;
    // The rest is not looked at, and the name makes sure that there is something.
    check(&format!("{name} {rest}"))
}
